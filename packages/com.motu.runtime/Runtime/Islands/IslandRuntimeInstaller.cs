using static Motu.Rendering.UnityObjectLifetime;
using System.Threading;
using System.Threading.Tasks;
using UnityEngine;
using Motu.Streaming;
using Motu.World;
using Motu.Towns;

namespace Motu.Islands
{
    public sealed partial class IslandGenerator
    {
        private sealed class IslandRuntimeInstaller
        {
            private readonly IslandGenerator generator;

            internal IslandRuntimeInstaller(IslandGenerator generator)
            {
                this.generator = generator;
            }

            internal async Task InstallAsync(
                IslandPreparedData prepared,
                IslandGenerationRequest request,
                float worldSize,
                CancellationToken cancellationToken,
                UnityFrameBudget frameBudget)
            {
                generator.ReportLoadingProgress(.78f);
                var descriptor = request.Descriptor;
                generator.ClearGeneratedContent();
                generator.DestroyRuntimeMaterials();
                generator.BuildRuntimeMaterials(prepared.materialTextures);
                generator.BindTerrainFieldCoordinates(descriptor, request.CoastalInlandSouth);
                await frameBudget.YieldIfExceededAsync(cancellationToken);

                generator.islandRuntime = IslandRuntime.Create(
                    descriptor,
                    generator.transform);
                generator.islandRuntime.Lod3DistanceMetres = generator.Lod3DistanceMetres;
                generator.runtimeRoot = generator.islandRuntime.gameObject;
                generator.TransferMaterialOwnershipToRuntime();
                generator.UpdateMaterialTransforms(true);
                generator.islandHandle = prepared.TakeHandle();
                generator.islandRuntime.AdoptNativeHandle(generator.islandHandle);

                generator.CreateSurfaceTextures(prepared.surfaceMaps, prepared.lodSurfaceMaps);
                await frameBudget.YieldIfExceededAsync(cancellationToken);
                generator.CreateSeaMaskTexture(prepared.seaMask);
                await frameBudget.YieldIfExceededAsync(cancellationToken, true);

                generator.BindWorldEnvironment(worldSize);
                await frameBudget.YieldIfExceededAsync(cancellationToken);

                generator.islandRuntime.SetCoastalWaveMask(
                    generator.worldEnvironment,
                    generator.seaMaskTexture,
                    worldSize);

                var caveRoot = new GameObject("Caves");
                caveRoot.transform.SetParent(generator.runtimeRoot.transform, false);
                var caves = caveRoot.AddComponent<CaveStreamer>();
                generator.islandRuntime.SetCaveStreamer(caves);
                await caves.InitializeAsync(prepared.caves, generator.terrainMaterial, cancellationToken, frameBudget);

                generator.ReportLoadingProgress(.85f);
                var terrainRoot = new GameObject("Terrain Tiles");
                terrainRoot.transform.SetParent(generator.runtimeRoot.transform, false);
                generator.terrainStreamer = terrainRoot.AddComponent<TerrainTileStreamer>();
                generator.islandRuntime.SetTerrainStreamer(generator.terrainStreamer);
                generator.terrainStreamer.Caves = caves;
                await generator.terrainStreamer.InitializeAsync(
                    generator.islandHandle,
                    generator.terrainMaterial,
                    generator.terrainLod1Material,
                    generator.terrainLod2Material,
                    generator.grassMaterial,
                    generator.rockMaterial,
                    generator.fallenLogMaterial,
                    generator.reedMaterial,
                    generator.fernMaterial,
                    generator.riverMaterial,
                    generator.meshEdgeMaterial,
                    worldSize,
                    prepared.overviewTiles,
                    prepared.riverTiles,
                    prepared.riverRockTiles,
                    prepared.forest,
                    prepared.reedTiles,
                    prepared.fernTiles,
                    prepared.waterfallFeet,
                    prepared.colliderHeightMap,
                    generator.Rendering.ShowRivers,
                    generator.Rendering.ShowGrass,
                    generator.Rendering.ShowRocks,
                    generator.Forest.ShowForests,
                    generator.Reeds.ShowReeds,
                    generator.Ferns.ShowFerns,
                    cancellationToken,
                    frameBudget,
                    prepared.boulderColliders,
                    prepared.wheat);
                generator.ReportLoadingProgress(.94f);
                generator.terrainStreamer.InstallRoadDecorations(prepared.town?.roadDecorations,
                    request.RoadsideDecorationVariants, request.TownSeed);
                generator.terrainStreamer.SetWaterfallFootDebug(
                    generator.DebugSettings.ShowWaterfallFeet);
                generator.islandRuntime.InstallLod3(prepared.lod3, IslandRuntime.HorizonSinkDepth(request.Generation),
                    generator.Generation.TerrainShape);
                generator.islandRuntime.InstallBirdPerches(prepared.landBirdPerches, generator.Forest.ShowForests, prepared.colliderHeightMap.maximumHeight);
                generator.islandRuntime.SetTownRenderer(TownRenderer.Install(generator.runtimeRoot.transform,
                    prepared.town, worldSize, terrainTextures: generator.terrainMaterialTextures, roadsOnTerrain: true,
                    useBuildingLodBudget: true, terrainDirtColour: prepared.materialTextures.colours.Dirt,
                    decorationCatalogue: request.Profile.Towns.decorationCatalogue, roadSignFont: request.Profile.Towns.roadSignFont));
                if (generator.Navigation.Enabled)
                    IslandNavigationIntegration.Install?.Invoke(generator.islandRuntime, prepared, generator.Navigation);
                generator.islandRuntime.Activate();
                var viewer = generator.Streaming.Target;
                if (viewer != null) generator.islandRuntime.SetViewPosition(viewer.position);

                generator.ResetAppliedLiveSettings();
                generator.ApplyLiveSettings();
                if (generator.Streaming.Target != null)
                {
                    generator.terrainStreamer.SetPlayerPosition(
                        generator.Streaming.Target.position);
                }
            }
        }
    }
}
