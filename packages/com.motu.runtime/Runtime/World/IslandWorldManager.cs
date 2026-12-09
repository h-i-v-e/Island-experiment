using System;
using System.Collections.Generic;
using System.Threading;
using UnityEngine;
using Motu.Interop;
using Motu.Islands;
using Motu.Settings;
using Motu.Towns;

namespace Motu.World
{
    [DefaultExecutionOrder(-1000)]
    [DisallowMultipleComponent]
    [UnityEngine.Scripting.APIUpdating.MovedFrom(true, sourceNamespace: "", sourceAssembly: "Assembly-CSharp", sourceClassName: "IslandWorldManager")]
    public sealed partial class IslandWorldManager : MonoBehaviour, IWorldSurfaceQuery, ITerrainFootprintQuery
    {
        public const float IslandSizeMetres = 2000f;

        private sealed class IslandRuntimeEntry
        {
            internal IslandDescriptor Descriptor { get; }
            internal IslandGenerator Generator { get; set; }
            internal IslandHorizonRenderer Horizon { get; set; }
            internal IslandGenerationRequest GenerationRequest { get; }
            internal float RetryAfterTime { get; set; }
            internal bool Queued { get; set; }
            internal bool Generating { get; set; }
            // The preparation worker samples this when it reaches the texture bakes.
            internal volatile bool LoadInForeground;
            internal int GenerationToken { get; set; }
            internal CancellationTokenSource GenerationCancellation { get; set; }

            internal IslandRuntimeEntry(
                IslandGenerationRequest generationRequest)
            {
                if (generationRequest == null) throw new ArgumentNullException(nameof(generationRequest));
                // World streaming requires a disk backing even if the standalone factory disables caching.
                if (generationRequest.SnapshotPath == null)
                {
                    var profile = generationRequest.Profile.Clone();
                    profile.Generation.UseSnapshotCache = true;
                    generationRequest = IslandGenerationRequest.FromOwnedProfile(generationRequest.RandomSeed,
                        generationRequest.IslandGridPosition, profile, generationRequest.MaterialColours,
                        generationRequest.IslandId, generationRequest.CoastalInlandSouth);
                }
                GenerationRequest = generationRequest;
                Descriptor = generationRequest.Descriptor;
            }
        }

        [Header("Island Source")]
        [Tooltip("Required component that decides whether each grid cell contains an island and returns its complete generation request.")]
        [SerializeField] private MonoBehaviour islandGenerationRequestFactoryComponent;

        [Header("World Environment")]
        [Tooltip("Optional shared world environment asset. Inline values remain the scene fallback.")]
        [SerializeField] private WorldEnvironmentConfiguration worldEnvironmentConfiguration;
        [SerializeField] private WorldEnvironmentSettings worldEnvironmentSettings =
            new WorldEnvironmentSettings();
        [SerializeField] private IslandCloudSettings worldClouds = new IslandCloudSettings();
        [Tooltip("Optional scene component that updates all runtime wind, wave and cloud properties. Derive your script from WorldWeatherDriver.")]
        [SerializeField] private WorldWeatherDriver weatherDriver;

        private WorldWeatherState? pendingWeather;
        private WorldEnvironmentSettings runtimeEnvironmentSettings;

        [Header("World Grid Discovery")]
        [Min(1000f)] [SerializeField] private float discoveryRadiusMetres = 16000f;
        [Min(1000f)] [SerializeField] private float generationRadiusMetres = 10500f;
        [Min(0.05f)] [SerializeField] private float discoveryRefreshSeconds = 0.5f;

        [Header("Generation Priority")]
        [Min(0f)] [SerializeField] private float velocityLookAheadSeconds = 24f;
        [Min(0f)] [SerializeField] private float maximumLookAheadMetres = 8000f;
        [Range(0.1f, 1f)] [SerializeField] private float forwardPriorityMultiplier = 0.65f;
        [Min(0f)] [SerializeField] private float cancellationHysteresisMetres = 1800f;
        [Range(0.5f, 16f)] [SerializeField] private float installationBudgetMilliseconds = 4f;

        [Header("Player Routing")]
        [SerializeField] private Transform streamingTarget;

        [Header("Island Residency")]
        [Tooltip("Discard lightweight silhouettes beyond this distance from the island edge.")]
        [Min(100f)] [SerializeField] private float unloadRadiusMetres = 12500f;
        [Tooltip("Maximum number of detailed island runtimes retained; silhouettes do not consume these slots.")]
        [Range(1, 8)] [SerializeField] private int maximumLoadedIslandCount = 3;
        [Min(1f)] [SerializeField] private float failedGenerationRetrySeconds = 15f;

        [Header("Detailed Island Streaming")]
        [Tooltip("Distance from the island centre, or outside a coastal section's footprint, where detailed terrain switches to LOD3. Can also be changed at runtime for hardware quality settings.")]
        [InspectorName("Visual LOD3 Distance (m)")]
        [Min(1f)] [SerializeField] private float lod3DistanceMetres = IslandRuntime.DefaultLod3DistanceMetres;
        [Tooltip("Begin loading details this far before the visual LOD3 switch. Travel prediction also preloads approaching islands.")]
        [Min(0f)] [SerializeField] private float detailPreloadMarginMetres = 500f;
        [Tooltip("Additional preparation margin based on travel speed. Capped by Maximum Look Ahead Metres; resident island and worker limits still apply.")]
        [Min(0f)] [SerializeField] private float detailPreparationLeadSeconds = 120f;
        [Tooltip("Retain detailed meshes, textures and native data this far beyond the preload radius to avoid repeated loading.")]
        [Min(100f)] [SerializeField] private float detailUnloadHysteresisMetres = 300f;

        /// <summary>World-space distance from an island's centre at which its full-island LOD3 replaces detailed terrain.</summary>
        public float Lod3DistanceMetres
        {
            get => lod3DistanceMetres;
            set
            {
                if (float.IsNaN(value) || float.IsInfinity(value) || value < 1f)
                    throw new ArgumentOutOfRangeException(nameof(value), "LOD3 distance must be finite and at least one metre.");
                lod3DistanceMetres = value;
                nextDiscoveryTime = 0f;
                nextDesertDiscoveryTime = 0f;
                if (hasQueryPosition) UpdateResidencyAndFocus(lastQueryPosition);
            }
        }

        public int HorizonIslandCount
        {
            get
            {
                var count = 0;
                foreach (var entry in managedIslands.Values)
                    if (entry.Horizon != null) count++;
                return count;
            }
        }

        private readonly Dictionary<Vector2Int, IslandRuntimeEntry> managedIslands =
            new Dictionary<Vector2Int, IslandRuntimeEntry>();
        private readonly HashSet<Vector2Int> discoveryScanCells =
            new HashSet<Vector2Int>();
        private readonly List<Vector2Int> removalCells = new List<Vector2Int>();
        private readonly TownBuildingLodBudget townLods = new TownBuildingLodBudget();
        private CancellationTokenSource shutdown;
        private WorldEnvironmentController worldEnvironment;
        private IslandRuntimeEntry currentGeneration;
        private bool foregroundLoading;
        private IslandGenerator focusedIsland;
        private bool queueRunning;
        private bool destroyed;
        private Vector3 lastQueryPosition;
        private Vector3 projectedGenerationPosition;
        internal Vector3 smoothedVelocity;
        private Vector3 previousTargetPosition;
        private bool hasQueryPosition;
        private float observedDetailPreparationSeconds;
        internal bool hasPreviousTargetPosition;
        internal float nextDiscoveryTime;
        private Vector2Int? lastDiscoveryCell;
        private IIslandGenerationRequestFactory islandGenerationRequestFactory;

        public IslandGenerator FocusedIsland => focusedIsland;
        public IIslandGenerationRequestFactory IslandGenerationRequestFactory
        {
            get => islandGenerationRequestFactory;
            set => islandGenerationRequestFactory = value;
        }
        public int ResidentIslandLimit => Mathf.Max(maximumLoadedIslandCount, 1);
        public int NativeHandleCount => NativeIslandHandle.ActiveCount;
        public WorldEnvironmentSettings GlobalEnvironmentSettings => EnvironmentSettings;
        public WorldEnvironmentController EnvironmentController => worldEnvironment;
        public Vector2 LogicalPlayerPosition => new Vector2(
            lastQueryPosition.x,
            lastQueryPosition.z);
        public int KnownIslandCount => managedIslands.Count;
        public int LoadedIslandCount
        {
            get
            {
                var count = 0;
                foreach (var entry in managedIslands.Values)
                {
                    if (entry.Generator != null && entry.Generator.HasRuntime)
                    {
                        count++;
                    }
                }
                return count;
            }
        }
        public int QueuedIslandCount
        {
            get
            {
                var count = 0;
                foreach (var entry in managedIslands.Values)
                {
                    if (entry.Queued)
                    {
                        count++;
                    }
                }
                return count;
            }
        }
        public int GeneratingIslandCount => currentGeneration != null ? 1 : 0;

        public bool HasIsland(Vector2Int islandGridPosition)
        {
            return IslandGenerationRequestFactory != null
                && IslandGenerationRequestFactory.HasIsland(islandGridPosition);
        }

        /// <summary>Whether this cell contains an island, coast or inland desert, regardless of residency.</summary>
        public bool HasTerrainInCell(Vector2Int cell) =>
            IsDesertCell(new WorldSectionCell(cell.x, cell.y)) || HasIsland(cell);

        /// <summary>Whether terrain is expected at this position, regardless of residency.</summary>
        public bool HasTerrainAt(Vector3 worldPosition) =>
            TerrainSurfaceCoordinates.IsFinite(worldPosition)
            && (IsDesertAt(worldPosition)
                || (TryGetIslandCell(worldPosition, out var cell) && HasIsland(cell)));

        private WorldEnvironmentSettings EnvironmentSettings =>
            runtimeEnvironmentSettings ?? (worldEnvironmentConfiguration != null
                ? worldEnvironmentConfiguration.Environment
                : worldEnvironmentSettings ??= new WorldEnvironmentSettings());
        private IslandCloudSettings CloudSettings =>
            worldEnvironmentConfiguration != null
                ? worldEnvironmentConfiguration.Clouds
                : worldClouds ??= new IslandCloudSettings();

        public void ConfigureIslandGenerationRequestFactory(MonoBehaviour factoryComponent)
        {
            islandGenerationRequestFactoryComponent = factoryComponent;
            islandGenerationRequestFactory = factoryComponent as IIslandGenerationRequestFactory
                ?? throw new ArgumentException(
                    $"{factoryComponent?.GetType().Name ?? "null"} must implement "
                    + $"{nameof(IIslandGenerationRequestFactory)}.",
                    nameof(factoryComponent));
        }

        public void ConfigureWorldEnvironment(Light sunlight, Material seaMaterial)
        {
            worldEnvironmentSettings.AssignSceneReferences(sunlight, seaMaterial);
        }

        /// <summary>Override this voyage's environment seed before Awake, preserving authored settings.</summary>
        public void ConfigureEnvironmentSeed(int seed)
        {
            if (worldEnvironment != null)
                throw new InvalidOperationException("Configure the environment seed before world initialization.");
            runtimeEnvironmentSettings = EnvironmentSettings.WithSeed(seed);
        }

        public WorldWeatherDriver WeatherDriver
        {
            get => weatherDriver;
            set
            {
                weatherDriver = value;
                if (worldEnvironment != null) worldEnvironment.WeatherDriver = value;
            }
        }

        public WorldWeatherState Weather => worldEnvironment != null && worldEnvironment.IsInstalled
            ? worldEnvironment.Weather
            : pendingWeather ?? WorldWeatherState.FromEnvironment(EnvironmentSettings);

        public void ApplyWeather(WorldWeatherState weather)
        {
            if (worldEnvironment != null && worldEnvironment.IsInstalled)
            {
                worldEnvironment.ApplyWeather(weather);
            }
            else
            {
                pendingWeather = weather.Validated();
            }
        }

        public void SetWind(Vector2 direction, float speedMetresPerSecond)
        {
            var updated = Weather;
            updated.WindDirection = direction;
            updated.WindSpeedMetresPerSecond = speedMetresPerSecond;
            ApplyWeather(updated);
        }

        private void Awake()
        {
            shutdown = new CancellationTokenSource();
            ResolveIslandGenerationRequestFactory();
            worldEnvironment = WorldEnvironmentController.FindOrCreate();
            var target = ResolveStreamingTarget();
            UpdateSunLatitude(target);
            worldEnvironment.Initialize(
                EnvironmentSettings,
                CloudSettings,
                IslandSizeMetres,
                IslandSizeMetres * 2.1f,
                target);
            worldEnvironment.WeatherDriver = weatherDriver;
            if (pendingWeather.HasValue)
            {
                worldEnvironment.ApplyWeather(pendingWeather.Value);
                pendingWeather = null;
            }
        }

        private void ResolveIslandGenerationRequestFactory()
        {
            if (islandGenerationRequestFactory != null)
            {
                return;
            }
            if (islandGenerationRequestFactoryComponent == null)
            {
                throw new InvalidOperationException(
                    $"IslandWorldManager requires an {nameof(IIslandGenerationRequestFactory)} component.");
            }
            islandGenerationRequestFactory =
                islandGenerationRequestFactoryComponent as IIslandGenerationRequestFactory;
            if (islandGenerationRequestFactory == null)
            {
                throw new InvalidOperationException(
                    $"{islandGenerationRequestFactoryComponent.GetType().Name} must implement "
                    + $"{nameof(IIslandGenerationRequestFactory)}.");
            }
        }

        private void Update()
        {
            var target = ResolveStreamingTarget();
            UpdateSunLatitude(target);
            if (target == null)
            {
                if (currentGeneration != null) currentGeneration.LoadInForeground = false;
                return;
            }

            UpdateTravelPrediction(target.position);
            lastQueryPosition = target.position;
            hasQueryPosition = true;
            UpdateForegroundGeneration();
            UpdateDesertStreaming();
            var cell = TryGetIslandCell(lastQueryPosition, out var islandCell) ? islandCell : (Vector2Int?)null;
            if (cell != lastDiscoveryCell || Time.unscaledTime >= nextDiscoveryTime)
            {
                lastDiscoveryCell = cell;
                nextDiscoveryTime = Time.unscaledTime + discoveryRefreshSeconds;
                RefreshDiscovery(lastQueryPosition, projectedGenerationPosition);
            }
            QueueDesiredGeneration();
            CancelObsoleteGeneration();
            UpdateResidencyAndFocus(lastQueryPosition);
            worldEnvironment?.SetFollowTarget(target);
            if (!queueRunning && HasReadyQueuedIsland())
            {
                ProcessGenerationQueue();
            }
        }

        private void LateUpdate()
        {
            foreach (var entry in managedIslands.Values)
            {
                var generator = entry.Generator;
                if (generator != null
                    && generator.HasRuntime)
                {
                    generator.SyncSharedWorldLighting(worldEnvironment);
                }
            }
        }

        private void OnDestroy()
        {
            destroyed = true;
            shutdown?.Cancel();
            ClearDesertSections();
            desertPreparation = null;
            preparingDesert = null;
            foreach (var entry in managedIslands.Values)
            {
                entry.GenerationToken++;
                entry.GenerationCancellation?.Cancel();
                DestroyGenerator(entry);
                DestroyHorizon(entry);
            }
            shutdown?.Dispose();
            shutdown = null;
            managedIslands.Clear();
            discoveryScanCells.Clear();
            removalCells.Clear();
        }

        public void SetStreamingTarget(Transform target)
        {
            streamingTarget = target;
            // Entry and teleportation are not travel velocity. Discover around the
            // new target immediately instead of projecting beyond a large jump.
            hasPreviousTargetPosition = false;
            smoothedVelocity = Vector3.zero;
            nextDiscoveryTime = 0f;
            nextDesertDiscoveryTime = 0f;
            worldEnvironment?.SetFollowTarget(target);
            UpdateSunLatitude(target);
            if (target != null)
            {
                PrepareStreamingAt(target.position);
            }
            else
            {
                if (currentGeneration != null) currentGeneration.LoadInForeground = false;
                SetFocusedIsland(null, default);
            }
        }

        /// <summary>Prioritizes preparation and installation of the focused island while gameplay is covered.</summary>
        public void SetForegroundLoading(bool active)
        {
            foregroundLoading = active;
            UpdateForegroundGeneration();
        }

        private void UpdateForegroundGeneration()
        {
            var entry = currentGeneration;
            if (entry != null)
                entry.LoadInForeground = foregroundLoading && IsCurrentPlayerCell(entry);
        }

        public void PrepareStreamingAt(Vector3 worldPosition)
        {
            lastQueryPosition = worldPosition;
            projectedGenerationPosition = worldPosition;
            hasQueryPosition = true;
            UpdateForegroundGeneration();
            UpdateResidencyAndFocus(worldPosition);
        }

        private void UpdateSunLatitude(Transform target)
        {
            if (worldEnvironment == null) return;
            worldEnvironment.SunLatitudeOverrideDegrees = target != null
                && IslandGenerationRequestFactory is CoherentIslandFactory coherent
                    ? coherent.GetSunLatitudeDegrees(target.position.z)
                    : (float?)null;
        }

        /// <summary>Reports unfinished island terrain under the streaming target.</summary>
        public bool TryGetCurrentIslandLoading(out float progress)
        {
            progress = 0f;
            if (!isActiveAndEnabled) return false;
            var target = ResolveStreamingTarget();
            // Desert colliders stream independently of island preparation and its modal splash.
            if (target == null || IsDesertAt(target.position)) return false;
            if (!TryGetIslandCell(target.position, out var cell)
                || !managedIslands.TryGetValue(cell, out var entry)) return false;

            var generator = entry.Generator;
            if (generator == null) return true;
            if (!generator.IsGenerating) return !generator.HasActiveRuntime;
            progress = generator.LoadingProgress;
            return true;
        }

        /// <summary>Read-only terrain collider residency at a world position.</summary>
        public bool HasActiveTerrainColliderAt(Vector3 worldPosition)
        {
            if (TryGetDesertCell(worldPosition, out var desertCell))
                return GetDesertTile(desertCell)?.HasActiveCollider == true;
            if (!TryGetIslandCell(worldPosition, out var cell)
                || !managedIslands.TryGetValue(cell, out var entry)) return false;
            var terrain = entry.Generator != null ? entry.Generator.Runtime?.TerrainStreamer : null;
            return terrain != null && terrain.HasActiveColliderAt(worldPosition);
        }

        /// <summary>Whether an unattended body can simulate here without missing island collision.</summary>
        public bool IsTerrainCollisionReadyAt(Vector3 worldPosition)
        {
            // Empty sea cells never have terrain colliders. Their absence must
            // not freeze floating bodies when the player leaves them behind.
            return IslandGenerationRequestFactory != null
                && TryGetIslandCell(worldPosition, out var cell) && !HasTerrainInCell(cell)
                || HasActiveTerrainColliderAt(worldPosition);
        }

        /// <summary>Read the generated surface without changing streaming focus.</summary>
        public bool TryGetTerrainSurface(Vector3 worldPosition, out TerrainSurfaceSample sample)
        {
            sample = default;
            if (TryGetDesertCell(worldPosition, out var desertCell))
            {
                var desert = GetDesertTile(desertCell);
                return desert != null && desert.TryGetTerrainSurface(worldPosition, out sample);
            }
            return TryGetIslandCell(worldPosition, out var cell) && managedIslands.TryGetValue(cell, out var entry)
                && entry.Generator != null && entry.Generator.TryGetTerrainSurface(worldPosition, out sample);
        }

        public bool TrySnapToTerrain(
            Vector3 approximateWorldPoint,
            out Vector3 worldPoint)
        {
            PrepareStreamingAt(approximateWorldPoint);
            if (TryGetDesertCell(approximateWorldPoint, out var desertCell))
            {
                worldPoint = approximateWorldPoint;
                var desert = GetDesertTile(desertCell);
                if (desert == null || !desert.HasActiveCollider
                    || !desert.TryGetGroundHeight(approximateWorldPoint, out var height)) return false;
                worldPoint.y = height;
                return true;
            }
            if (focusedIsland != null
                && focusedIsland.TrySnapToTerrain(approximateWorldPoint, out worldPoint))
            {
                return true;
            }
            worldPoint = approximateWorldPoint;
            return false;
        }

        public float GetTerrainOrSeaHeight(Vector3 approximateWorldPoint)
        {
            if (TrySnapToTerrain(approximateWorldPoint, out var terrainPoint))
            {
                return Mathf.Max(SeaLevelWorldY(), terrainPoint.y);
            }
            if (TryGetDesertHeight(approximateWorldPoint, out var desertHeight))
                return Mathf.Max(SeaLevelWorldY(), desertHeight);
            return SeaLevelWorldY();
        }

        public void SetFirstPersonViewActive(bool active)
        {
            worldEnvironment?.SetFirstPersonViewActive(active);
        }

        private void OnValidate()
        {
            lod3DistanceMetres = float.IsNaN(lod3DistanceMetres) || float.IsInfinity(lod3DistanceMetres)
                ? IslandRuntime.DefaultLod3DistanceMetres : Mathf.Max(1f, lod3DistanceMetres);
            nextDiscoveryTime = 0f;
            nextDesertDiscoveryTime = 0f;
        }

        private float DetailPreloadRadius => Lod3DistanceMetres + Mathf.Max(
            Mathf.Max(0f, detailPreloadMarginMetres),
            Mathf.Min(Mathf.Max(0f, maximumLookAheadMetres),
                smoothedVelocity.magnitude * PreparationLeadSeconds));
        private float PreparationLeadSeconds => Mathf.Max(Mathf.Max(0f, detailPreparationLeadSeconds),
            observedDetailPreparationSeconds > 0 ? observedDetailPreparationSeconds * 1.5f + 15f : 0f);
        private float DetailUnloadRadius => DetailPreloadRadius + Mathf.Max(100f, detailUnloadHysteresisMetres);
        private float EffectiveGenerationRadius => Mathf.Max(generationRadiusMetres, DetailPreloadRadius);
        private float EffectiveDiscoveryRadius => Mathf.Max(discoveryRadiusMetres, EffectiveUnloadRadius());

        private float ViewerDistance(IslandRuntimeEntry entry, Vector3 position)
        {
            var relative = position - new Vector3((float)entry.Descriptor.LogicalXMetres,
                SeaLevelWorldY(), (float)entry.Descriptor.LogicalZMetres);
            var generation = entry.GenerationRequest.Generation;
            return generation.TerrainShape == IslandTerrainShape.CoastalStrip
                ? CoastalDetailDistance(generation, relative)
                : relative.magnitude;
        }

        internal static float CoastalDetailDistance(IslandGenerationSettings generation, Vector3 relative)
        {
            var size = generation.WorldSizeMetres;
            // Bay relief is bounded above before the extra watershed ridge.
            // The shallow-water floor retains full fine noise; include its
            // amplitude and room for staged displacement/deposition below sea.
            var fieldBound = 1f + .30f * generation.ContinentalNoiseStrength + 2f * generation.DetailNoiseStrength
                + Mathf.Abs(generation.LandMassOffset);
            var maximum = IslandRuntime.HorizonSinkDepth(generation);
            var minimum = -generation.MaximumHeightMetres * fieldBound * .28f
                - size * (Mathf.Sqrt(2f) * generation.SeabedDepthDistanceRatio + .25f);
            var outside = IslandRuntime.OffsetOutsideCoastalSection(relative);
            outside.y = relative.y < minimum ? minimum - relative.y : Mathf.Max(relative.y - maximum, 0f);
            return outside.magnitude;
        }

        private bool WantsDetailedIsland(IslandRuntimeEntry entry) =>
            IsCurrentPlayerCell(entry) || ViewerDistance(entry, lastQueryPosition) <= DetailPreloadRadius
            || ViewerDistance(entry, projectedGenerationPosition) <= DetailPreloadRadius;

        private bool KeepsDetailedIsland(IslandRuntimeEntry entry) =>
            IsCurrentPlayerCell(entry) || ViewerDistance(entry, lastQueryPosition) <= DetailUnloadRadius
            || ViewerDistance(entry, projectedGenerationPosition) <= DetailPreloadRadius;

        private bool NeedsGeneration(IslandRuntimeEntry entry) => entry.Horizon == null
            || (WantsDetailedIsland(entry) && (entry.Generator == null || !entry.Generator.HasRuntime));

        private bool IsBeyondCoastalHorizon(IslandRuntimeEntry entry, Vector3 viewer)
        {
            if (entry.GenerationRequest.Generation.TerrainShape != IslandTerrainShape.CoastalStrip) return false;
            var cell = entry.Descriptor.WorldCell;
            var coast = new WorldSectionCell(cell.x, cell.y);
            var inlandSouth = entry.GenerationRequest.CoastalInlandSouth;
            var connectsToInlandTerrain = CoastConnectsToDesert(entry);
            return CoastSubmersion(coast, inlandSouth, viewer, connectsToInlandTerrain) >= 1f
                && CoastSubmersion(coast, inlandSouth, projectedGenerationPosition, connectsToInlandTerrain) >= 1f;
        }

        private bool CoastConnectsToDesert(IslandRuntimeEntry entry) =>
            IslandGenerationRequestFactory is CoherentIslandFactory factory
            && entry.GenerationRequest.Generation.TerrainShape == IslandTerrainShape.CoastalStrip
            && entry.Descriptor.WorldCell.y == (entry.GenerationRequest.CoastalInlandSouth
                ? factory.BottomCoastRow : factory.TopCoastRow);

        private void UpdateResidencyAndFocus(Vector3 worldPosition)
        {
            var updateTownLods = townLods.BeginUpdate();
            foreach (var entry in managedIslands.Values)
            {
                var generator = entry.Generator;
                if (generator != null) generator.Lod3DistanceMetres = Lod3DistanceMetres;
                var beyondRetention = DistanceFromIslandEdge(DistanceToDescriptor(entry.Descriptor, worldPosition),
                    entry.Descriptor) > EffectiveUnloadRadius()
                    && DistanceFromIslandEdge(DistanceToDescriptor(entry.Descriptor, projectedGenerationPosition),
                        entry.Descriptor) > EffectiveUnloadRadius();
                if (!entry.Generating && (beyondRetention || IsBeyondCoastalHorizon(entry, worldPosition)))
                {
                    if (focusedIsland == generator) focusedIsland = null;
                    generator?.Clear();
                    DestroyHorizon(entry);
                    continue;
                }
                if (generator != null && !generator.IsGenerating && generator.HasRuntime)
                {
                    if (!KeepsDetailedIsland(entry))
                    {
                        if (focusedIsland == generator) focusedIsland = null;
                        // The independently owned silhouette survives releasing the complete runtime.
                        generator.Clear();
                    }
                    else
                    {
                        generator.Runtime.ConnectsToInlandTerrain = CoastConnectsToDesert(entry);
                        generator.Runtime.SetViewPosition(worldPosition);
                        var town = generator.Runtime.Town;
                        if (updateTownLods && town != null && town.isActiveAndEnabled)
                            townLods.Consider(town, worldPosition);
                        // An adjacent island can already be visible before the
                        // viewer crosses its grid boundary. Start its bounded
                        // terrain/collision neighborhood at that approach too.
                        generator.PrepareStreamingAt(worldPosition);
                    }
                }
                entry.Horizon?.SetViewPosition(worldPosition,
                    generator == null || generator.IsGenerating || !generator.HasRuntime, Lod3DistanceMetres);
            }
            if (updateTownLods) townLods.Apply();
            SetFocusedIsland(SelectFocusedIsland(worldPosition), worldPosition);
        }

        private static void DestroyHorizon(IslandRuntimeEntry entry)
        {
            if (entry.Horizon == null) return;
            Motu.Rendering.UnityObjectLifetime.DestroyUnityObject(entry.Horizon.gameObject);
            entry.Horizon = null;
        }

        private void InstallHorizon(IslandRuntimeEntry entry, IslandPreparedMesh mesh)
        {
            var root = new GameObject($"Island horizon {entry.Descriptor.WorldCell}");
            root.transform.SetParent(transform, false);
            root.transform.SetPositionAndRotation(new Vector3((float)entry.Descriptor.LogicalXMetres,
                SeaLevelWorldY(), (float)entry.Descriptor.LogicalZMetres), entry.GenerationRequest.WorldRotation);
            try
            {
                var horizon = root.AddComponent<IslandHorizonRenderer>();
                var generation = entry.GenerationRequest.Generation;
                horizon.Initialize(mesh, IslandRuntime.HorizonSinkDepth(generation), generation.TerrainShape,
                    CoastConnectsToDesert(entry));
                horizon.SetViewPosition(lastQueryPosition, true, Lod3DistanceMetres);
                if (entry.Horizon != null) entry.Horizon.gameObject.SetActive(false);
                DestroyHorizon(entry);
                entry.Horizon = horizon;
            }
            catch { Motu.Rendering.UnityObjectLifetime.DestroyUnityObject(root); throw; }
        }

        private IslandGenerator SelectFocusedIsland(Vector3 worldPosition)
        {
            return TryGetIslandCell(worldPosition, out var cell) && managedIslands.TryGetValue(cell, out var entry)
                && entry.Generator != null
                && entry.Generator.HasRuntime
                && !entry.Generator.IsGenerating
                    ? entry.Generator
                    : null;
        }

        private void SetFocusedIsland(IslandGenerator selected, Vector3 worldPosition)
        {
            if (selected != null && selected.Runtime.State == IslandRuntimeState.Dormant)
            {
                selected.SetRuntimeDormant(false);
            }
            if (focusedIsland != selected)
            {
                // The manager continues preparing every visible neighbor. A
                // grid-cell handoff must not tear down the old island's nearby
                // terrain/colliders while a ship still straddles that boundary.
                if (focusedIsland != null) focusedIsland.Streaming.Target = null;
                focusedIsland = selected;
            }
            if (focusedIsland != null)
            {
                focusedIsland.SetStreamingTarget(streamingTarget);
                focusedIsland.PrepareStreamingAt(worldPosition);
            }
            worldEnvironment?.SetFollowTarget(streamingTarget);
        }

        private void DestroyGenerator(IslandRuntimeEntry entry)
        {
            var generator = entry.Generator;
            if (generator == null)
            {
                return;
            }
            generator.Clear();
            entry.Generator = null;
            if (Application.isPlaying)
            {
                Destroy(generator.gameObject);
            }
            else
            {
                DestroyImmediate(generator.gameObject);
            }
        }

        private bool IsPreferredResident(IslandRuntimeEntry candidate)
        {
            var availableSlots = ResidentIslandLimit;
            if (availableSlots <= 0)
            {
                return false;
            }

            var betterCandidates = 0;
            foreach (var other in managedIslands.Values)
            {
                if (other == candidate || !WantsDetailedIsland(other)
                    || !IsInsideGenerationCorridor(other, 0f))
                {
                    continue;
                }
                if (CompareGenerationPriority(other, candidate) < 0
                    && ++betterCandidates >= availableSlots)
                {
                    return false;
                }
            }
            return true;
        }

        private int CompareGenerationPriority(
            IslandRuntimeEntry first,
            IslandRuntimeEntry second)
        {
            // Terrain needed now wins over predicted destinations; lookahead
            // must not displace the island beneath the viewer at the resident cap.
            var comparison = IsCurrentPlayerCell(second).CompareTo(IsCurrentPlayerCell(first));
            if (comparison != 0) return comparison;
            comparison = NeedsImmediateDetails(second).CompareTo(NeedsImmediateDetails(first));
            if (comparison != 0) return comparison;
            comparison = WantsDetailedIsland(second).CompareTo(WantsDetailedIsland(first));
            if (comparison != 0) return comparison;
            comparison = GenerationPriority(first).CompareTo(
                GenerationPriority(second));
            return comparison != 0
                ? comparison
                : string.CompareOrdinal(
                    first.Descriptor.IslandId,
                    second.Descriptor.IslandId);
        }

        private bool IsCurrentPlayerCell(IslandRuntimeEntry entry) =>
            hasQueryPosition && TryGetIslandCell(lastQueryPosition, out var cell) && entry.Descriptor.WorldCell == cell;

        private bool NeedsImmediateDetails(IslandRuntimeEntry entry) =>
            IsCurrentPlayerCell(entry) || ViewerDistance(entry, lastQueryPosition) <= Lod3DistanceMetres;

        private bool ReserveResidentCapacity(
            IslandRuntimeEntry incoming,
            out bool releasedRuntime)
        {
            releasedRuntime = false;
            if (incoming.Generator != null && incoming.Generator.HasRuntime)
            {
                return true;
            }
            if (LoadedIslandCount < ResidentIslandLimit)
            {
                return true;
            }

            IslandRuntimeEntry eviction = null;
            foreach (var entry in managedIslands.Values)
            {
                if (entry == incoming
                    || entry.Generator == null
                    || !entry.Generator.HasRuntime
                    || entry.Generator == focusedIsland)
                {
                    continue;
                }
                if (eviction == null || CompareGenerationPriority(entry, eviction) > 0)
                {
                    eviction = entry;
                }
            }
            if (eviction == null)
            {
                return false;
            }

            eviction.Generator.Clear();
            eviction.Horizon?.SetViewPosition(lastQueryPosition, true, Lod3DistanceMetres);
            releasedRuntime = true;
            return LoadedIslandCount < ResidentIslandLimit;
        }

        private Transform ResolveStreamingTarget()
        {
            if (streamingTarget != null)
            {
                return streamingTarget;
            }
            return Camera.main != null ? Camera.main.transform : null;
        }

        private float SeaLevelWorldY()
        {
            return EnvironmentSettings.SeaLevelMetres;
        }

        private float EffectiveUnloadRadius()
        {
            return Mathf.Max(
                Mathf.Max(unloadRadiusMetres, generationRadiusMetres),
                Mathf.Max(DetailUnloadRadius + 1f, Lod3DistanceMetres + IslandRuntime.Lod3SubmersionRangeMetres));
        }

        public static Vector2Int WorldToCell(Vector3 worldPosition)
        {
            var halfCell = IslandSizeMetres * 0.5;
            return new Vector2Int(
                (int)Math.Floor((worldPosition.x + halfCell) / IslandSizeMetres),
                (int)Math.Floor((worldPosition.z + halfCell) / IslandSizeMetres));
        }

        private static bool TryGetIslandCell(Vector3 worldPosition, out Vector2Int islandCell)
        {
            islandCell = default;
            return WorldSectionCell.TryFromWorldPosition(worldPosition, out var section)
                && section.TryGetIslandCell(out islandCell);
        }

        public static Vector3 CellCentre(Vector2Int worldCell, float worldY = 0f)
        {
            return new Vector3(
                worldCell.x * IslandSizeMetres,
                worldY,
                worldCell.y * IslandSizeMetres);
        }

        private static float DistanceToDescriptor(
            IslandDescriptor descriptor,
            Vector3 position)
        {
            var x = descriptor.LogicalXMetres - position.x;
            var z = descriptor.LogicalZMetres - position.z;
            return (float)Math.Sqrt(x * x + z * z);
        }

        internal static float DistanceFromIslandEdge(
            float centreDistance,
            IslandDescriptor descriptor)
        {
            return Mathf.Max(
                0f,
                centreDistance - descriptor.EstimatedBoundingRadiusMetres);
        }

        internal static float HorizontalDistance(Vector3 first, Vector3 second)
        {
            var x = first.x - second.x;
            var z = first.z - second.z;
            return Mathf.Sqrt(x * x + z * z);
        }


    }
}
