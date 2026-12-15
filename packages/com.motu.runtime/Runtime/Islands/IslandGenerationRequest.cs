using System;
using UnityEngine;
using Motu.Interop;
using Motu.Settings;
using Motu.World;
using Motu.Towns;

namespace Motu.Islands
{
    public sealed class IslandGenerationRequest
    {
        public int RandomSeed => Descriptor.Seed;
        public Vector2Int IslandGridPosition => Descriptor.WorldCell;
        public string IslandId => Descriptor.IslandId;
        public float WorldSizeMetres => IslandWorldManager.IslandSizeMetres;
        public bool CoastalInlandSouth { get; }
        public Quaternion WorldRotation => CoastalInlandSouth
            ? new Quaternion(0f, 1f, 0f, 0f) : Quaternion.identity;
        public IslandGenerationSettings Generation => Profile?.Generation;
        public IslandRiverSettings Rivers => Profile?.Rivers;
        public IslandForestSettings Forest => Profile?.Forest;
        public IslandReedSettings Reeds => Profile?.Reeds;
        public IslandFernSettings Ferns => Profile?.Ferns;
        public IslandCaveSettings Caves => Profile?.Caves;
        public IslandNavigationSettings Navigation => Profile?.Navigation;
        public IslandRenderingSettings Rendering => Profile?.Rendering;
        public IslandDebugSettings DebugSettings => Profile?.DebugSettings;

        internal IslandDescriptor Descriptor { get; }
        internal MotuNative.Options Options { get; }
        internal CoastalStripNative.Options? CoastalStripOptions { get; }
        internal string TownRecipeJson { get; }
        internal string VillageRecipeJson { get; }
        internal bool TownRoadsRequested { get; }
        internal bool StartingHarbourRequested { get; }
        internal TownDependencyData[] TownDependencies { get; }
        internal TownRoadDecorationPrefab[] RoadsideDecorationPrefabs { get; } = Array.Empty<TownRoadDecorationPrefab>();
        internal TownRoadDecorationVariant[] RoadsideDecorationVariants { get; } = Array.Empty<TownRoadDecorationVariant>();
        internal ulong TownSeed { get; }
        internal string SettlementNameCorpus { get; }
        internal MotuNative.ForestOptions ForestOptions { get; }
        internal HybridForestNative.Options HybridForestOptions => Profile.Forest.HybridOptions;
        internal MotuNative.ReedOptions ReedOptions { get; }
        internal MotuNative.FernOptions FernOptions { get; }
        internal CaveNative.Options CaveOptions { get; }
        internal CaveNative.NetworkOptions CaveNetworkOptions { get; }
        internal CaveNative.WalkOptions CaveWalkOptions { get; }
        public IslandMaterialColours MaterialColours { get; }
        internal int MaterialTextureResolution { get; }
        internal string SnapshotPath { get; }
        internal string TownRoadHorizonPath { get; }
        internal long SnapshotCacheBudgetBytes { get; }
        internal IslandGenerationProfile Profile { get; }

        public IslandGenerationRequest(
            int randomSeed,
            Vector2Int islandGridPosition,
            IslandGenerationProfile profile,
            IslandMaterialColours materialColours,
            string stableId = null)
            : this(
                IslandDescriptor.Request(
                    randomSeed,
                    islandGridPosition,
                    stableId),
                Require(profile, nameof(profile)).Clone(),
                materialColours)
        {
        }

        public IslandGenerationRequest(
            int randomSeed,
            Vector2Int islandGridPosition,
            IslandGenerationSettings generation,
            IslandRiverSettings rivers,
            IslandForestSettings forest,
            IslandReedSettings reeds,
            IslandFernSettings ferns,
            IslandRenderingSettings rendering,
            IslandMaterialColours materialColours,
            string stableId = null)
            : this(
                IslandDescriptor.Request(
                    randomSeed,
                    islandGridPosition,
                    stableId),
                generation,
                rivers,
                forest,
                reeds,
                ferns,
                rendering,
                null,
                materialColours)
        {
        }

        public IslandGenerationRequest(
            int randomSeed,
            Vector2Int islandGridPosition,
            IslandGenerationSettings generation,
            IslandRiverSettings rivers,
            IslandForestSettings forest,
            IslandReedSettings reeds,
            IslandFernSettings ferns,
            IslandRenderingSettings rendering,
            IslandDebugSettings debugSettings,
            IslandMaterialColours materialColours,
            string stableId = null)
            : this(
                IslandDescriptor.Request(
                    randomSeed,
                    islandGridPosition,
                    stableId),
                generation,
                rivers,
                forest,
                reeds,
                ferns,
                rendering,
                debugSettings,
                materialColours)
        {
        }

        internal IslandGenerationRequest(
            IslandDescriptor descriptor,
            IslandGenerationSettings generation,
            IslandRiverSettings rivers,
            IslandForestSettings forest,
            IslandReedSettings reeds,
            IslandFernSettings ferns,
            IslandRenderingSettings rendering,
            IslandDebugSettings debugSettings,
            IslandMaterialColours materialColours)
            : this(
                descriptor,
                new IslandGenerationProfile(
                    generation,
                    rivers,
                    forest,
                    reeds,
                    ferns,
                    rendering,
                    debugSettings),
                materialColours)
        {
        }

        // Only use with a fresh profile whose ownership is transferred to this request.
        internal static IslandGenerationRequest FromOwnedProfile(
            int seed, Vector2Int cell, IslandGenerationProfile profile,
            IslandMaterialColours colours, string stableId = null, bool coastalInlandSouth = false,
            bool startingHarbour = false) =>
            new IslandGenerationRequest(IslandDescriptor.Request(seed, cell, stableId), profile, colours,
                coastalInlandSouth, startingHarbour);

        private IslandGenerationRequest(
            IslandDescriptor descriptor,
            IslandGenerationProfile profile,
            IslandMaterialColours materialColours,
            bool coastalInlandSouth = false,
            bool startingHarbour = false)
        {
            Profile = Require(profile, nameof(profile));
            Profile.Generation.Seed = descriptor.Seed;
            CoastalInlandSouth = coastalInlandSouth
                && Profile.Generation.TerrainShape == IslandTerrainShape.CoastalStrip;
            StartingHarbourRequested = CoastalInlandSouth && startingHarbour;

            Descriptor = Profile.Generation.TerrainShape == IslandTerrainShape.CoastalStrip
                ? descriptor.WithBoundingRadius(WorldSizeMetres * Mathf.Sqrt(0.5f))
                : descriptor;
            Options = Profile.Generation.ToNativeOptions(Profile.Rivers);
            CoastalStripOptions = Profile.Generation.ToNativeCoastalStripOptions(descriptor.WorldCell, CoastalInlandSouth);
            // Capture Unity assets on the requesting thread, before native worker execution.
            TownDependencies = Array.Empty<TownDependencyData>();
            if (CoastalStripOptions.HasValue)
            {
                // Use the effective cave setting for generation and the snapshot key.
                Profile.Caves.Enabled = false;
                TownRecipeJson = Profile.Towns.CaptureJson(out var dependencies, out var villageRecipe);
                VillageRecipeJson = villageRecipe;
                TownDependencies = dependencies;
                var corpus = Profile.Towns.settlementNameCorpus;
                if (corpus != null) SettlementNameCorpus = corpus.text;
            }
            TownSeed = CoastalStripOptions.HasValue
                ? ((ulong)(uint)descriptor.Seed << 32) | CoastalStripOptions.Value.sectionIndex : 0UL;
            ForestOptions = Profile.Generation.ToNativeForestOptions(Profile.Forest);
            ReedOptions = Profile.Generation.ToNativeReedOptions(Profile.Reeds);
            FernOptions = Profile.Generation.ToNativeFernOptions(Profile.Ferns);
            CaveOptions = Profile.Caves.ToNative();
            CaveNetworkOptions = Profile.Caves.ToNativeNetwork();
            CaveWalkOptions = Profile.Caves.ToNativeWalk();
            MaterialColours = materialColours;
            MaterialTextureResolution = Profile.Rendering.MaterialTextureResolution;
            SnapshotCacheBudgetBytes = Profile.Generation.SnapshotCacheBudgetBytes;
            SnapshotPath = Profile.Generation.UseSnapshotCache
                ? IslandSnapshotCache.PathFor(this)
                : null;
            TownRoadsRequested = TownRecipeJson != null && Profile.Towns.roadsEnabled;
            if (TownRoadsRequested || StartingHarbourRequested)
                TownRoadHorizonPath = IslandHorizonCache.TownRoadPathFor(SnapshotPath, TownRecipeJson, TownSeed,
                    VillageRecipeJson, StartingHarbourRequested);
            if (TownRoadsRequested)
            {
                var roadside = Profile.Towns.roadsideDecorationCatalogue;
                if (roadside != null)
                {
                    RoadsideDecorationVariants = roadside.CaptureRoadsideVariants(out var footprints);
                    RoadsideDecorationPrefabs = footprints;
                }
            }
        }

        internal void ApplyProfileTo(IslandGenerator generator)
        {
            if (generator == null) throw new ArgumentNullException(nameof(generator));
            if (Profile == null)
            {
                return;
            }
            generator.ApplyRequestProfile(Profile);
        }

        private static T Require<T>(T value, string parameterName) where T : class =>
            value ?? throw new ArgumentNullException(parameterName);

    }
}
