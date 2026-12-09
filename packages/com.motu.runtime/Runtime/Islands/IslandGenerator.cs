using static Motu.Rendering.UnityObjectLifetime;
using System;
using System.Threading;
using System.Threading.Tasks;
using UnityEngine;
using Debug = UnityEngine.Debug;
using Motu.Interop;
using Motu.Rendering;
using Motu.Settings;
using Motu.Streaming;
using Motu.World;

namespace Motu.Islands
{
    [UnityEngine.Scripting.APIUpdating.MovedFrom(true, sourceNamespace: "", sourceAssembly: "Assembly-CSharp", sourceClassName: "IslandGenerator")]
    public sealed partial class IslandGenerator : MonoBehaviour, IWorldSurfaceQuery, ITerrainFootprintQuery
    {
        private const float SeaHeight = 0f;
        private const float RockPatchNoiseDetailScale = 8f;
        private static readonly int IslandWorldToLocalId = Shader.PropertyToID(
            "_IslandWorldToLocal");
        private static readonly int WaterSkyExposureId = Shader.PropertyToID(
            "_WaterSkyExposure");
        private static readonly int NightStrengthId = Shader.PropertyToID(
            "_MotuNightStrength");

        [Header("Streaming")]
        [SerializeField] private IslandStreamingSettings streaming = new IslandStreamingSettings();

        [HideInInspector] [SerializeField]
        private IslandCloudSettings clouds = new IslandCloudSettings();

        private NativeIslandHandle islandHandle;
        private IslandRuntime islandRuntime;
        private TerrainTileStreamer terrainStreamer;
        private GameObject runtimeRoot;
        private WorldEnvironmentController worldEnvironment;
        private bool managedByWorld;
        private float lod3DistanceMetres = IslandRuntime.DefaultLod3DistanceMetres;
        private Material terrainMaterial;
        private Material terrainLod1Material;
        private Material terrainLod2Material;
        private Material grassMaterial;
        private Texture2D terrainNormalTexture;
        private Texture2D terrainOcclusionTexture;
        private Texture2D terrainLod1NormalTexture;
        private Texture2D terrainLod1OcclusionTexture;
        private Texture2D terrainLod2NormalTexture;
        private Texture2D terrainLod2OcclusionTexture;
        private Texture2D seaMaskTexture;
        private Texture3D cliffNoiseTexture;
        private Texture2D riverNoiseTexture;
        private Texture2D grassPatchNoiseTexture;
        private TerrainMaterialTextureArrays terrainMaterialTextures;
        private Material rockMaterial;
        internal Material fallenLogMaterial;
        private Texture2D fallenLogBarkAlbedoTexture;
        private Texture2D fallenLogBarkHeightTexture;
        private Texture2D fallenLogBarkNormalTexture;
        private Texture2D fallenLogBarkOcclusionTexture;
        private Material riverMaterial;
        private Material seaMaterial;
        private Material meshEdgeMaterial;
        private Material reedMaterial;
        private Material fernMaterial;
        private string status = "Ready";
        private readonly IslandGenerationLifecycle generationLifecycle =
            new IslandGenerationLifecycle();
        private IslandGenerationProfile activeProfile;
        private IslandRuntimeLoop runtimeLoop;
        private SharedNoiseTexture cliffNoiseLease, riverNoiseLease, grassNoiseLease;
        private bool? appliedShowRivers;
        private bool? appliedShowGrass;
        private bool? appliedShowRocks;
        private bool? appliedShowForests;
        private bool? appliedShowReeds;
        private Color? appliedReedBaseColour;
        private Color? appliedReedTipColour;
        private bool? appliedShowFerns;
        private Color? appliedFernBaseColour;
        private Color? appliedFernTipColour;
        private bool? appliedShowMeshEdges;
        private bool? appliedWaterfallDebug;
        private Color? appliedGrassColourA;
        private Color? appliedGrassColourB;
        private float appliedGrassColourNoiseWorldSize = float.NaN;
        private float currentSkyExposure = 1f;
        private float currentNightStrength;
        private Matrix4x4 appliedWorldToLocal;
        private bool hasAppliedWorldToLocal;

        private float loadingProgress;
        internal float LoadingProgress => Volatile.Read(ref loadingProgress);

        private void ReportLoadingProgress(float progress) => Volatile.Write(ref loadingProgress, progress);

        public bool IsGenerating => generationLifecycle.IsGenerating;
        public bool HasActiveRuntime => islandRuntime != null
            && islandRuntime.State == IslandRuntimeState.Active;
        public bool HasRuntime => islandRuntime != null
            && islandRuntime.State != IslandRuntimeState.Disposed;
        internal bool HasInstalledWorldEnvironment => worldEnvironment != null
            && worldEnvironment.SkyMaterial != null
            && worldEnvironment.SeaMaterial != null;
        public IslandRuntime Runtime => islandRuntime;
        public int GeneratedRiverTileCount => terrainStreamer != null ? terrainStreamer.GeneratedRiverTileCount : 0;
        public bool TryGetRiverInspectionPoint(out Vector3 point)
        {
            point = default;
            return terrainStreamer != null && terrainStreamer.TryGetRiverInspectionPoint(out point);
        }
        internal float Lod3DistanceMetres
        {
            get => lod3DistanceMetres;
            set
            {
                lod3DistanceMetres = value;
                if (islandRuntime != null) islandRuntime.Lod3DistanceMetres = value;
            }
        }
        public string Status => status;
        public float WorldSizeMetres => Generation.WorldSizeMetres;
        private IslandGenerationProfile Profile =>
            activeProfile ?? throw new InvalidOperationException(
                "IslandGenerator requires a complete IslandGenerationRequest before use.");
        public IslandGenerationSettings Generation => Profile.Generation;
        public IslandRiverSettings Rivers => Profile.Rivers;
        public IslandForestSettings Forest => Profile.Forest;
        public IslandReedSettings Reeds => Profile.Reeds;
        public IslandFernSettings Ferns => Profile.Ferns;
        public IslandCaveSettings Caves => Profile.Caves;
        public IslandNavigationSettings Navigation => Profile.Navigation;
        public IslandStreamingSettings Streaming => streaming;
        public IslandRenderingSettings Rendering => Profile.Rendering;
        public IslandDebugSettings DebugSettings => Profile.DebugSettings;
        private IslandRuntimeLoop RuntimeLoop =>
            runtimeLoop ??= new IslandRuntimeLoop(this);

        private void OnDisable()
        {
            RuntimeLoop.Disable();
        }

        internal static void EnsureCameraDepthTexture(Camera camera)
        {
            if (camera != null && !PlanarWaterReflection.IsReflectionCamera(camera))
            {
                camera.depthTextureMode |= DepthTextureMode.Depth;
            }
        }

        private void Update()
        {
            RuntimeLoop.Update();
        }

        private void OnValidate()
        {
            if (!generationLifecycle.IsGenerating && islandRuntime == null)
            {
                activeProfile = null;
            }
            if (!HasSupportedTransform())
            {
                Debug.LogWarning(
                    "IslandGenerator currently requires a unit scale and rotation around the Y axis only.",
                    this);
            }
        }

        private void OnDestroy()
        {
            generationLifecycle.MarkDestroyed();
            ClearGeneratedContent();
            DestroyRuntimeMaterials();
        }

        private bool HasSupportedTransform()
        {
            var scale = transform.lossyScale;
            return Mathf.Approximately(scale.x, 1f)
                && Mathf.Approximately(scale.y, 1f)
                && Mathf.Approximately(scale.z, 1f)
                && Vector3.Dot(transform.up, Vector3.up) > 0.99999f;
        }

        public Task<bool> GenerateAsync(
            IslandGenerationRequest request,
            CancellationToken externalCancellation = default,
            float installationFrameBudgetMilliseconds = 4f)
            => GenerateAsync(request, externalCancellation, installationFrameBudgetMilliseconds, null);

        internal async Task<bool> GenerateAsync(
            IslandGenerationRequest request,
            CancellationToken externalCancellation,
            float installationFrameBudgetMilliseconds,
            Action<IslandPreparedMesh> publishHorizon,
            Func<bool> loadInForeground = null)
        {
            if (request == null) throw new ArgumentNullException(nameof(request));
            if (generationLifecycle.IsGenerating)
            {
                return false;
            }
            if (!HasSupportedTransform())
            {
                status = "Island transform must use unit scale and Y-axis rotation only.";
                Debug.LogError(status, this);
                return false;
            }

            if (islandRuntime != null) Clear();
            request.ApplyProfileTo(this);
            if (!generationLifecycle.TryBegin(externalCancellation, out var cancellation))
            {
                return false;
            }
            ReportLoadingProgress(.03f);
            status = "Generating island on CPU in background...";
            IslandPreparedData prepared = null;
            var installationStarted = false;
            var islandSeed = request.RandomSeed;
            var worldSize = request.WorldSizeMetres;
            var installationBudget = new UnityFrameBudget(
                installationFrameBudgetMilliseconds, loadInForeground);

            try
            {
                // Open-sea islands defer the full-resolution navigation copy until
                // the viewer is close. A standalone island still bakes at install.
                prepared = await IslandGenerationWorker.GenerateAsync(
                    request,
                    cancellation.Token,
                    prepareNavigation: !managedByWorld,
                    reportProgress: ReportLoadingProgress,
                    loadInForeground: loadInForeground);
                cancellation.Token.ThrowIfCancellationRequested();
                if (generationLifecycle.IsDestroyed || !isActiveAndEnabled)
                {
                    return false;
                }

                // The same native preparation supplies both detail and its
                // independently owned fallback. Do not generate, discard and
                // reload an entire cold island just to obtain its silhouette.
                publishHorizon?.Invoke(prepared.lod3);

                status = "Uploading generated island...";
                installationStarted = true;
                var runtimeInstaller = new IslandRuntimeInstaller(this);
                await runtimeInstaller.InstallAsync(
                    prepared,
                    request,
                    worldSize,
                    cancellation.Token,
                    installationBudget);

                generationLifecycle.StopTimer();
                status = IslandGenerationStatus.Installed(terrainStreamer, generationLifecycle.Elapsed,
                    prepared.materialTextures.loadedFromCache, worldSize, prepared.loadedFromSnapshot, islandSeed,
                    prepared.caves.caves.Length, prepared.caves.branchCount);
                return true;
            }
            catch (OperationCanceledException)
            {
                if (installationStarted)
                {
                    ClearGeneratedContent();
                    DestroyRuntimeMaterials();
                }
                if (!generationLifecycle.IsDestroyed)
                {
                    status = "Generation cancelled.";
                }
                return false;
            }
            catch (Exception exception)
            {
                status = exception.Message;
                Debug.LogException(exception);
                if (installationStarted)
                {
                    islandRuntime?.MarkFailed();
                    ClearGeneratedContent();
                    DestroyRuntimeMaterials();
                }
                return false;
            }
            finally
            {
                prepared?.Dispose();
                generationLifecycle.End(cancellation);
            }
        }

        public void Clear()
        {
            generationLifecycle.Cancel();
            ClearGeneratedContent();
            DestroyRuntimeMaterials();
            status = "Cleared";
        }

        public void SetStreamingTarget(Transform target)
        {
            Streaming.Target = target;
            if (terrainStreamer != null && terrainStreamer.gameObject.activeInHierarchy && target != null)
            {
                terrainStreamer.SetPlayerPosition(target.position);
            }
            else if (target == null)
            {
                terrainStreamer?.ClearPlayerFocus();
            }
        }

        public void PrepareStreamingAt(Vector3 worldPosition)
        {
            if (terrainStreamer != null && terrainStreamer.gameObject.activeInHierarchy)
                terrainStreamer.SetPlayerPosition(worldPosition);
        }

        public void ClearStreamingFocus()
        {
            terrainStreamer?.ClearPlayerFocus();
        }

        /// <summary>Bind a host-owned ocean and lighting before standalone generation.</summary>
        public void ConfigureEnvironment(WorldEnvironmentController environment)
        {
            if (generationLifecycle.IsGenerating || islandRuntime != null)
            {
                throw new InvalidOperationException(
                    "The environment must be configured before island generation starts.");
            }
            worldEnvironment = environment
                ?? throw new ArgumentNullException(nameof(environment));
        }

        internal void ConfigureWorldManagement(WorldEnvironmentController environment)
        {
            ConfigureEnvironment(environment);
            managedByWorld = true;
        }

        internal void ApplyRequestProfile(IslandGenerationProfile profile)
        {
            if (profile == null) throw new ArgumentNullException(nameof(profile));
            if (generationLifecycle.IsGenerating || islandRuntime != null)
            {
                throw new InvalidOperationException(
                    "An island request profile must be applied before generation starts.");
            }
            activeProfile = profile.Clone();
        }

        public void Configure(
            IslandGenerationRequest request,
            Transform streamingTarget = null)
        {
            if (request == null) throw new ArgumentNullException(nameof(request));
            if (generationLifecycle.IsGenerating || islandRuntime != null)
            {
                throw new InvalidOperationException(
                    "An island request must be selected before generation starts.");
            }
            request.ApplyProfileTo(this);
            Streaming.Target = streamingTarget;
        }

        internal void SetRuntimeDormant(bool dormant)
        {
            if (islandRuntime == null
                || islandRuntime.State == IslandRuntimeState.Disposed
                || islandRuntime.State == IslandRuntimeState.Installing)
            {
                return;
            }
            if (dormant)
            {
                terrainStreamer?.ClearPlayerFocus();
                Streaming.Target = null;
            }
            islandRuntime.SetDormant(dormant);
        }


        internal void SyncSharedWorldLighting(WorldEnvironmentController environment)
        {
            if (environment == null)
            {
                return;
            }
            currentSkyExposure = environment.SkyExposure;
            currentNightStrength = environment.NightStrength;
            // Unity's null check also rejects destroyed material wrappers.
            if (riverMaterial != null) riverMaterial.SetFloat(WaterSkyExposureId, currentSkyExposure);
            SyncHostLighting();
        }

        public bool TryRaycastOverview(Ray worldRay, out Vector3 worldPoint)
        {
            if (terrainStreamer != null)
            {
                return terrainStreamer.TryRaycastOverview(worldRay, out worldPoint);
            }
            worldPoint = default;
            return false;
        }

        public bool TrySnapToTerrain(Vector3 approximateWorldPoint, out Vector3 worldPoint)
        {
            if (terrainStreamer != null)
            {
                return terrainStreamer.TrySnapToCurrentCollider(
                    approximateWorldPoint,
                    out worldPoint);
            }
            worldPoint = approximateWorldPoint;
            return false;
        }

        public float GetTerrainOrSeaHeight(Vector3 approximateWorldPoint)
        {
            var surfaceHeight = transform.TransformPoint(Vector3.up * SeaHeight).y;
            if (TrySnapToTerrain(approximateWorldPoint, out var terrainPoint))
            {
                surfaceHeight = Mathf.Max(surfaceHeight, terrainPoint.y);
            }
            return surfaceHeight;
        }

        public bool TryGetTerrainSurface(Vector3 worldPosition, out TerrainSurfaceSample sample)
        {
            sample = default;
            return terrainStreamer != null && terrainStreamer.TryGetTerrainSurface(worldPosition, out sample);
        }

        public void ConfigureSceneReferences(
            Transform streamingTarget,
            Material terrainTemplate,
            Material grassTemplate,
            Material riverTemplate,
            Material seaTemplate,
            Material rockTemplate,
            Material treeFoliageTemplate = null)
        {
            Streaming.Target = streamingTarget;
            Rendering.AssignMaterialTemplates(
                terrainTemplate,
                grassTemplate,
                riverTemplate,
                seaTemplate,
                rockTemplate,
                treeFoliageTemplate);
        }

        private void ClearGeneratedContent()
        {
            if (islandRuntime != null)
            {
                islandRuntime.Dispose();
                islandRuntime = null;
                ClearIslandRuntimeAliases();
                ResetAppliedLiveSettings();
                return;
            }
            if (terrainStreamer != null)
            {
                terrainStreamer.Dispose();
                DestroyUnityObject(terrainStreamer.gameObject);
                terrainStreamer = null;
            }
            DestroyUnityObject(runtimeRoot);
            runtimeRoot = null;
            ClearTerrainMaterialMaps(terrainMaterial);
            ClearTerrainMaterialMaps(terrainLod1Material);
            ClearTerrainMaterialMaps(terrainLod2Material);
            DestroyUnityObject(terrainNormalTexture);
            DestroyUnityObject(terrainOcclusionTexture);
            DestroyUnityObject(terrainLod1NormalTexture);
            DestroyUnityObject(terrainLod1OcclusionTexture);
            DestroyUnityObject(terrainLod2NormalTexture);
            DestroyUnityObject(terrainLod2OcclusionTexture);
            DestroyUnityObject(seaMaskTexture);
            terrainNormalTexture = null;
            terrainOcclusionTexture = null;
            terrainLod1NormalTexture = null;
            terrainLod1OcclusionTexture = null;
            terrainLod2NormalTexture = null;
            terrainLod2OcclusionTexture = null;
            seaMaskTexture = null;

            islandHandle?.Dispose();
            islandHandle = null;
            ResetAppliedLiveSettings();
        }

        private static void ClearTerrainMaterialMaps(Material material)
        {
            if (material == null) return;
            material.SetTexture("_WorldNormal", null);
            material.SetTexture("_Occlusion", null);
        }

        private void ClearIslandRuntimeAliases()
        {
            islandHandle = null;
            terrainStreamer = null;
            runtimeRoot = null;
            terrainMaterialTextures = null;
            terrainMaterial = null;
            terrainLod1Material = null;
            terrainLod2Material = null;
            grassMaterial = null;
            rockMaterial = null;
            reedMaterial = null;
            fernMaterial = null;
            riverMaterial = null;
            meshEdgeMaterial = null;
            terrainNormalTexture = null;
            terrainOcclusionTexture = null;
            terrainLod1NormalTexture = null;
            terrainLod1OcclusionTexture = null;
            terrainLod2NormalTexture = null;
            terrainLod2OcclusionTexture = null;
            seaMaskTexture = null;
            cliffNoiseTexture = null;
            riverNoiseTexture = null;
            grassPatchNoiseTexture = null;
            cliffNoiseLease = riverNoiseLease = grassNoiseLease = null;
        }


    }
}
