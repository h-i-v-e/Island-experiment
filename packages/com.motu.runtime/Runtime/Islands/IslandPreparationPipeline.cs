using static Motu.Interop.VegetationPreparation;
using static Motu.Interop.MaterialPreparation;
using static Motu.Interop.WaterPreparation;
using static Motu.Interop.TerrainPreparation;
using System;
using System.Collections.Generic;
using System.IO;
using System.Runtime.InteropServices;
using System.Threading;
using System.Threading.Tasks;
using UnityEngine;
using Debug = UnityEngine.Debug;
using Motu.Interop;
using Motu.Rendering;
using Motu.Streaming;
using Motu.Towns;

namespace Motu.Islands
{
    internal static class IslandPreparationPipeline
    {
        private const int SurfaceMapDimension = 2048;

        internal static IslandPreparedData PrepareIsland(
            IslandGenerationRequest request,
            CancellationToken cancellationToken,
            bool prepareNavigation = true,
            Action<float> reportProgress = null,
            Func<bool> loadInForeground = null)
        {
            if (request == null) throw new ArgumentNullException(nameof(request));
            return PrepareIsland(
                request.Descriptor.Seed,
                request.Options,
                request.ForestOptions,
                request.ReedOptions,
                request.FernOptions,
                request.WorldSizeMetres,
                request.MaterialColours,
                request.MaterialTextureResolution,
                cancellationToken,
                request.HybridForestOptions,
                request.SnapshotPath,
                request.SnapshotCacheBudgetBytes,
                request.CaveOptions, request.CaveNetworkOptions, request.CaveWalkOptions,
                prepareNavigation && request.Navigation.Enabled && IslandNavigationIntegration.IsAvailable,
                request.CoastalStripOptions, request.TownRecipeJson, request.TownSeed, request.TownDependencies,
                request.VillageRecipeJson, request.Profile.Towns.roadsEnabled && request.Profile.Towns.connectSettlements,
                request.Profile.Towns.roadsideFieldWind * (request.CoastalInlandSouth ? -1f : 1f),
                request.SettlementNameCorpus, request.RoadsideDecorationPrefabs, reportProgress,
                request.StartingHarbourRequested, loadInForeground);
        }

        internal static IslandPreparedData PrepareIsland(
            int islandSeed,
            MotuNative.Options options,
            MotuNative.ForestOptions forestOptions,
            MotuNative.ReedOptions reedOptions,
            MotuNative.FernOptions fernOptions,
            float worldSize,
            IslandMaterialColours materialColours,
            int materialTextureResolution,
            CancellationToken cancellationToken,
            HybridForestNative.Options hybridForestOptions,
            string snapshotPath = null,
            long snapshotCacheBudgetBytes = 0L,
            CaveNative.Options? caveOptions = null,
            CaveNative.NetworkOptions? networkOptions = null,
            CaveNative.WalkOptions? walkOptions = null, bool prepareNavigation = true,
            CoastalStripNative.Options? coastalStripOptions = null,
            string townRecipeJson = null, ulong townSeed = 0UL, TownDependencyData[] townDependencies = null,
            string villageRecipeJson = null, bool connectSettlements = true, Vector2? roadsideFieldWind = null,
            string settlementNameCorpus = null, TownRoadDecorationPrefab[] roadsidePrefabs = null,
            Action<float> reportProgress = null, bool startingHarbour = false,
            Func<bool> loadInForeground = null)
        {
            cancellationToken.ThrowIfCancellationRequested();
            var handle = LoadOrGenerateNative(islandSeed, options, forestOptions, reedOptions,
                fernOptions, snapshotPath, snapshotCacheBudgetBytes, caveOptions, networkOptions,
                walkOptions, out var generated, hybridForestOptions, coastalStripOptions);
            try
            {
                cancellationToken.ThrowIfCancellationRequested();
                reportProgress?.Invoke(.30f);
                // Snapshots hold base terrain. Finish town grading and clearance before deriving terrain or decorations.
                var town = TownNative.Prepare(handle, townRecipeJson, townSeed, townDependencies, villageRecipeJson,
                    connectSettlements, coastalStripOptions.HasValue, roadsideFieldWind, settlementNameCorpus,
                    coastalStripOptions?.sectionCount ?? 0, roadsidePrefabs, startingHarbour,
                    loadInForeground?.Invoke() == true);
                var wheat = IslandPreparedWheat.Prepare(town, townSeed, worldSize, cancellationToken);
                cancellationToken.ThrowIfCancellationRequested();
                reportProgress?.Invoke(.42f);
                var (surfaceMaps, lodSurfaceMaps, seaMask) = PrepareSurfaceTextures(
                    handle, cancellationToken, loadInForeground?.Invoke() == true);
                cancellationToken.ThrowIfCancellationRequested();
                var materialTextures = PrepareMaterialTextures(
                    materialColours,
                    materialTextureResolution,
                    snapshotCacheBudgetBytes,
                    string.IsNullOrEmpty(snapshotPath)
                        ? null
                        : Path.GetDirectoryName(snapshotPath));
                cancellationToken.ThrowIfCancellationRequested();
                var colliderHeightMap = PrepareColliderHeightMap(handle, worldSize);
                cancellationToken.ThrowIfCancellationRequested();
                var navigationMesh = prepareNavigation ? PrepareNavigationMesh(handle, worldSize) : null;
                cancellationToken.ThrowIfCancellationRequested();
                var lod3 = PrepareLod3(handle, worldSize);
                var horizonPath = startingHarbour || !string.IsNullOrEmpty(town?.roads_json)
                    ? IslandHorizonCache.TownRoadPathFor(snapshotPath, townRecipeJson, townSeed, villageRecipeJson,
                        startingHarbour)
                    : snapshotPath;
                IslandHorizonCache.TrySave(horizonPath, lod3, snapshotCacheBudgetBytes, snapshotPath);
                cancellationToken.ThrowIfCancellationRequested();
                reportProgress?.Invoke(.59f);
                var overviewTiles = TerrainTileStreamer.PrepareOverviewTiles(handle, worldSize, wheat?.Fields, cancellationToken);
                cancellationToken.ThrowIfCancellationRequested();
                reportProgress?.Invoke(.68f);
                var riverTiles = PrepareRiverTiles(handle, worldSize);
                cancellationToken.ThrowIfCancellationRequested();
                var riverRockTiles = PrepareRiverRockTiles(handle, worldSize);
                var boulderColliders = PrepareBoulderColliders(handle, worldSize);
                cancellationToken.ThrowIfCancellationRequested();
                var forest = PrepareForestData(handle, worldSize, (town?.roadsideFields?.bushes?.Length ?? 0) > 0);
                cancellationToken.ThrowIfCancellationRequested();
                var reedTiles = ReedInstancesNative.Prepare(handle, worldSize);
                cancellationToken.ThrowIfCancellationRequested();
                var fernTiles = PrepareFernMeshGrid(handle, worldSize);
                cancellationToken.ThrowIfCancellationRequested();
                var waterfallFeet = PrepareWaterfallFeet(handle, worldSize);
                cancellationToken.ThrowIfCancellationRequested();
                var cavesPrepared = CavePreparation.Prepare(handle, worldSize, cancellationToken);
                var landBirdPerches = PrepareLandBirdPerches(handle, worldSize);
                cancellationToken.ThrowIfCancellationRequested();
                var result = new IslandPreparedData(
                    handle,
                    !generated,
                    surfaceMaps,
                    seaMask,
                    lod3,
                    overviewTiles,
                    riverTiles,
                    riverRockTiles,
                    forest,
                    reedTiles,
                    fernTiles,
                    waterfallFeet,
                    colliderHeightMap,
                    materialTextures,
                    cavesPrepared,
                    boulderColliders, navigationMesh, landBirdPerches,
                    lodSurfaceMaps: lodSurfaceMaps, town: town, wheat: wheat);
                handle = IntPtr.Zero;
                return result;
            }
            finally
            {
                if (handle != IntPtr.Zero)
                {
                    MotuNative.ReleaseMotu(handle);
                }
            }
        }

        private static (IslandPreparedSurfaceMaps surfaceMaps, IslandPreparedSurfaceMaps[] lodSurfaceMaps,
            IslandPreparedSeaMask seaMask) PrepareSurfaceTextures(
                IntPtr handle, CancellationToken cancellationToken, bool parallel)
        {
            IslandPreparedSurfaceMaps surfaceMaps = null;
            var lodSurfaceMaps = new IslandPreparedSurfaceMaps[2];
            IslandPreparedSeaMask seaMask = default;

            void BakeSurfaceMaps()
            {
                cancellationToken.ThrowIfCancellationRequested();
                surfaceMaps = PrepareSurfaceMaps(handle, SurfaceMapDimension);
            }
            void BakeLod1Atlas()
            {
                cancellationToken.ThrowIfCancellationRequested();
                lodSurfaceMaps[0] = PrepareSurfaceAtlas(handle, 1, 2048);
            }
            void BakeLod2Atlas()
            {
                cancellationToken.ThrowIfCancellationRequested();
                lodSurfaceMaps[1] = PrepareSurfaceAtlas(handle, 2, 1024);
            }
            void BakeSeaMask()
            {
                cancellationToken.ThrowIfCancellationRequested();
                seaMask = PrepareSeaMask(handle, SurfaceMapDimension);
            }

            // Town grading is complete. Each export reads the same island;
            // the two native atlas caches are initialized independently.
            if (parallel)
            {
                Parallel.Invoke(new ParallelOptions { CancellationToken = cancellationToken },
                    BakeSurfaceMaps, BakeLod1Atlas, BakeLod2Atlas, BakeSeaMask);
            }
            else
            {
                BakeSurfaceMaps();
                BakeLod1Atlas();
                BakeLod2Atlas();
                BakeSeaMask();
            }
            return (surfaceMaps, lodSurfaceMaps, seaMask);
        }

        internal static IslandPreparedMesh PrepareHorizon(IslandGenerationRequest request,
            CancellationToken cancellationToken)
        {
            cancellationToken.ThrowIfCancellationRequested();
            // Prefer the last detailed grade. A cold distant tile can use the base silhouette until its detailed handoff.
            if (IslandHorizonCache.TryLoad(request.TownRoadHorizonPath, out var cached)
                || IslandHorizonCache.TryLoad(request.SnapshotPath, out cached))
            {
                cancellationToken.ThrowIfCancellationRequested();
                return cached;
            }
            cancellationToken.ThrowIfCancellationRequested();
            var handle = LoadOrGenerateNative(request.RandomSeed, request.Options, request.ForestOptions,
                request.ReedOptions, request.FernOptions, request.SnapshotPath,
                request.SnapshotCacheBudgetBytes, request.CaveOptions, request.CaveNetworkOptions,
                request.CaveWalkOptions, out _, request.HybridForestOptions, request.CoastalStripOptions);
            try
            {
                cancellationToken.ThrowIfCancellationRequested();
                var mesh = PrepareLod3(handle, request.WorldSizeMetres);
                IslandHorizonCache.TrySave(request.SnapshotPath, mesh, request.SnapshotCacheBudgetBytes);
                cancellationToken.ThrowIfCancellationRequested();
                return mesh;
            }
            finally { MotuNative.ReleaseMotu(handle); }
        }

        internal static IntPtr LoadOrGenerateNative(int islandSeed, MotuNative.Options options,
            MotuNative.ForestOptions forestOptions, MotuNative.ReedOptions reedOptions,
            MotuNative.FernOptions fernOptions, string snapshotPath, long snapshotCacheBudgetBytes,
            CaveNative.Options? caveOptions, CaveNative.NetworkOptions? networkOptions,
            CaveNative.WalkOptions? walkOptions, out bool generated,
            HybridForestNative.Options hybridForestOptions, CoastalStripNative.Options? coastalStripOptions = null)
        {
            if (coastalStripOptions.HasValue) CoastalStripNative.EnsureCompatible();
            var handle = IslandSnapshotCache.TryLoad(snapshotPath, out var loadStatus);
            generated = handle == IntPtr.Zero;
            if (!generated) return handle;
            var caves = caveOptions ?? new Motu.Settings.IslandCaveSettings().ToNative();
            var network = networkOptions ?? new Motu.Settings.IslandCaveSettings { MaximumBranches = 0 }.ToNativeNetwork();
            var walk = walkOptions ?? new Motu.Settings.IslandCaveSettings { RandomWalk = false }.ToNativeWalk();
            if (CaveNative.CaveAlgorithmRevision() != CaveNative.AlgorithmRevision)
                throw new InvalidOperationException("The native cave library revision does not match this Unity build.");
            var hybrid = hybridForestOptions;
            if (coastalStripOptions.HasValue)
            {
                var strip = coastalStripOptions.Value;
                handle = CoastalStripNative.CreateMotuWithCoastalStrip(islandSeed, ref options,
                    ref forestOptions, ref reedOptions, ref fernOptions, ref caves, ref network, ref walk,
                    ref hybrid, ref strip);
            }
            else
                handle = HybridForestNative.CreateMotuWithHybridForest(islandSeed, ref options,
                    ref forestOptions, ref reedOptions, ref fernOptions, ref caves, ref network, ref walk, ref hybrid);
            if (handle == IntPtr.Zero)
            {
                // Copy on this worker before another native call replaces its error.
                var error = Marshal.PtrToStringUTF8(CaveNative.GetLastCaveGenerationError())
                    ?? $"island seed {islandSeed}: no native error was reported";
                throw new InvalidOperationException($"Rust CPU generation failed: {error}");
            }
            try
            {
                if (!string.IsNullOrEmpty(snapshotPath)
                    && !IslandSnapshotCache.TrySave(handle, snapshotPath, snapshotCacheBudgetBytes))
                    Debug.LogWarning($"Generated island {islandSeed} but could not cache its native snapshot "
                        + $"(previous load status {loadStatus}).");
                return handle;
            }
            catch { MotuNative.ReleaseMotu(handle); throw; }
        }

        internal static IslandPreparedMesh PrepareNavigationMesh(IntPtr handle, float worldSize)
        {
            // No spatial slice and no LOD transition morph. Cave openings and the
            // existing underwater render cutoff are retained by the native export.
            MotuNative.CreateMesh(handle, IntPtr.Zero, 0, 0, out var export);
            try
            {
                if (export.handle == IntPtr.Zero)
                    throw new InvalidOperationException("The native navigation terrain export failed.");
                return IslandMeshInterop.CopyNavigationMeshData(export, worldSize);
            }
            finally { MotuNative.ReleaseMesh(ref export); }
        }

        private static IslandPreparedMesh PrepareLod3(IntPtr handle, float worldSize)
        {
            MotuNative.CreateIslandLod3Mesh(handle, out var export);
            try
            {
                if (export.handle == IntPtr.Zero)
                    throw new InvalidOperationException("The native generator did not return an island LOD3 mesh.");
                return IslandMeshInterop.CopyOptionalGeneratedMeshData(export, worldSize);
            }
            finally { MotuNative.ReleaseMesh(ref export); }
        }

    }
}
