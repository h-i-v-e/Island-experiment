using System.Collections;
using Motu.Islands;
using Motu.Rendering;
using Motu.Settings;
using Motu.World;
using NUnit.Framework;
using UnityEngine;
using UnityEngine.TestTools;
using Object = UnityEngine.Object;

namespace Motu.Tests
{
    public sealed class DesertTerrainStreamingTests
    {
        [Test, Category("NativeIntegration")]
        public void RotatedDesertTileUsesSharedTerrainMaterialAndSupportsItsRenderedTriangles()
        {
            var host = new GameObject("Desert render and collision");
            var colours = new IslandMaterialColours(
                new Color(.64f, .52f, .31f), new Color(.45f, .38f, .3f), new Color(.71f, .6f, .38f));
            using var material = new DesertTerrainMaterial(colours, new IslandRenderingSettings());
            try
            {
                var rotation = new Quaternion(0f, 1f, 0f, 0f);
                var centre = new Vector3(4000f, 19f, -12000f);
                host.transform.SetPositionAndRotation(centre, rotation);
                var tile = host.AddComponent<DesertTerrainTile>();
                var prepared = DesertTerrainTile.Prepare(42, 2, 3, 0, 2000f, 400f);
                var fieldOffset = new Vector4(-4000f, 0f, 12000f, 0f);
                tile.Install(prepared, material.Material, fieldOffset);
                var renderer = host.GetComponentInChildren<MeshRenderer>();
                var mesh = host.GetComponentInChildren<MeshFilter>().sharedMesh;
                Assert.That(renderer.sharedMaterial, Is.SameAs(material.Material));
                Assert.That(renderer.sharedMaterial.shader.name, Is.EqualTo("Motu/Terrain Unified"));
                Assert.That(renderer.sharedMaterial.IsKeywordEnabled("MOTU_TERRAIN_LOD2"), Is.True);
                Assert.That(renderer.sharedMaterial.GetColor("_GroundDirtColor"), Is.EqualTo(colours.Dirt));
                Assert.That(tile.HasActiveCollider, Is.False);

                var block = new MaterialPropertyBlock();
                renderer.GetPropertyBlock(block);
                Assert.That(block.GetVector("_MotuTerrainFieldOffset"), Is.EqualTo(fieldOffset));
                var worldToLocal = block.GetMatrix("_IslandWorldToLocal");
                Assert.That(worldToLocal.MultiplyPoint3x4(centre), Is.EqualTo(Vector3.zero));
                Assert.That(worldToLocal.MultiplyVector(Vector3.forward), Is.EqualTo(Vector3.back));

                var point = centre + new Vector3(13.25f, 4000f, 137.5f);
                Assert.That(tile.TryGetGroundHeight(point, out var height, out var normal), Is.True);
                Assert.That(height, Is.GreaterThan(centre.y));
                Assert.That(normal.y, Is.GreaterThan(0f));
                var localPoint = host.transform.InverseTransformPoint(point);
                Assert.That(DesertTerrainTile.TrySampleProceduralGround(42, 2, 3, 0, 2000f, 400f,
                    localPoint, out var proceduralHeight), Is.True);
                Assert.That(proceduralHeight + centre.y, Is.EqualTo(height).Within(.002f));
                Assert.That(tile.TryGetGroundHeight(centre + Vector3.forward * 1000.1f, out _), Is.False);
                tile.SetHorizonOffset(175f, true);
                Assert.That(renderer.transform.localPosition.y, Is.EqualTo(-175f));
                Assert.That(tile.TryGetGroundHeight(point, out var groundUnderHorizon), Is.True);
                Assert.That(groundUnderHorizon, Is.EqualTo(height));
                tile.SetCollisionEnabled(true);
                Assert.That(renderer.transform.localPosition.y, Is.Zero);
                var collider = host.GetComponent<MeshCollider>();
                Assert.That(tile.HasActiveCollider, Is.True);
                Assert.That(collider.sharedMesh, Is.SameAs(mesh));
                Physics.SyncTransforms();
                Assert.That(collider.Raycast(new Ray(point, Vector3.down), out var hit, 5000f), Is.True);
                Assert.That(hit.point.y, Is.EqualTo(height).Within(.002f));
                Assert.That(Vector3.Distance(hit.normal, normal), Is.LessThan(.0001f));

                tile.SetCollisionEnabled(false);
                Assert.That(collider.sharedMesh, Is.Null);
                Assert.That(tile.HasActiveCollider, Is.False);
                Assert.That(tile.TryGetTerrainSurface(point, out var surface), Is.True);
                Assert.That(surface.GroundHeight, Is.EqualTo(height));
                Assert.That(surface.Kind, Is.EqualTo(TerrainSurfaceKind.Sand)
                    .Or.EqualTo(TerrainSurfaceKind.Dirt).Or.EqualTo(TerrainSurfaceKind.Stone));
            }
            finally { Object.DestroyImmediate(host); }
        }

        [UnityTest, Category("NativeIntegration"), Timeout(120000)]
        public IEnumerator DesertTraversesDistantRowsWithBoundedResidencyAndQueriesTheResidentGround()
        {
            var host = new GameObject("Desert world traversal");
            try
            {
                var factory = host.AddComponent<CoherentIslandFactory>();
                DesertTerrainNativeIntegrationTests.ConfigureFactory(factory);
                var world = host.AddComponent<IslandWorldManager>();
                world.ConfigureIslandGenerationRequestFactory(factory);
                var first = IslandWorldManager.CellCentre(
                    new Vector2Int(2, factory.TopCoastRow + 20), 100f) + Vector3.right * 998f;
                var far = IslandWorldManager.CellCentre(
                    new Vector2Int(-7, factory.BottomCoastRow - 90), 100f) + Vector3.right * 998f;
                var sea = factory.StartingPosition();
                Assert.That(world.HasTerrainAt(sea), Is.False);
                Assert.That(world.IsTerrainCollisionReadyAt(sea), Is.True);
                Assert.That(world.IsShipFootprintClear(Footprint(sea), 0f, 1f), Is.True);
                Assert.That(world.HasTerrainAt(first), Is.True);
                Assert.That(world.IsTerrainCollisionReadyAt(first), Is.False);
                var target = new GameObject("Desert walker").transform;
                target.SetParent(host.transform);
                foreach (var point in new[] { first, far })
                {
                    target.position = point;
                    world.SetStreamingTarget(target);
                    Assert.That(world.IsDesertAt(point), Is.True);
                    Assert.That(world.HasActiveTerrainColliderAt(point), Is.False);
                    Assert.That(world.TryGetCurrentIslandLoading(out _), Is.False);
                }
                var firstFootprint = Footprint(first);
                Assert.That(world.QueryTerrainFootprint(firstFootprint, out var pending),
                    Is.EqualTo(TerrainFootprintQueryStatus.Incomplete));
                Assert.That(pending.OpenSeaArea, Is.Zero);
                Assert.That(world.LoadedDesertSectionCount, Is.Zero, "Read-only ground queries must not stream.");
                var unstreamedHeight = world.GetTerrainOrSeaHeight(first);
                Assert.That(unstreamedHeight, Is.GreaterThan(0f));
                Assert.That(world.LoadedDesertSectionCount, Is.Zero);

                foreach (var point in new[] { first, far, first })
                {
                    target.position = point;
                    var acrossSeam = point + Vector3.right * 4f;
                    var footprint = Footprint(point);
                    var sawPartialFootprint = false;
                    var timeout = Time.realtimeSinceStartup + 25f;
                    do
                    {
                        world.PrepareStreamingAt(point);
                        world.UpdateDesertStreaming();
                        Assert.That(world.LoadedDesertSectionCount,
                            Is.LessThanOrEqualTo(IslandWorldManager.DesertSectionLimit));
                        if (!sawPartialFootprint && world.HasActiveTerrainColliderAt(point)
                            && !world.HasActiveTerrainColliderAt(acrossSeam))
                        {
                            Assert.That(world.QueryTerrainFootprint(footprint, out var partial),
                                Is.EqualTo(TerrainFootprintQueryStatus.Incomplete));
                            Assert.That(partial.HasTerrain, Is.True);
                            Assert.That(partial.OpenSeaArea, Is.Zero);
                            Assert.That(partial.UnknownArea, Is.GreaterThan(0d));
                            sawPartialFootprint = true;
                        }
                        yield return null;
                    } while ((!world.HasActiveTerrainColliderAt(point) || !world.HasActiveTerrainColliderAt(acrossSeam))
                        && Time.realtimeSinceStartup < timeout);
                    Assert.That(sawPartialFootprint, Is.True);
                    Assert.That(world.IsTerrainCollisionReadyAt(point), Is.True);
                    Assert.That(world.TryGetCurrentIslandLoading(out _), Is.False);
                    Assert.That(world.IsTerrainCollisionReadyAt(acrossSeam), Is.True);
                    Assert.That(world.KnownIslandCount, Is.Zero);
                    Assert.That(world.LoadedDesertSectionCount, Is.GreaterThanOrEqualTo(2));
                    Assert.That(world.DesertColliderCount, Is.EqualTo(2));
                    Assert.That(world.TryGetAccurateTerrainSurface(point, out var height, out var normal), Is.True);
                    if (point == first) Assert.That(height, Is.EqualTo(unstreamedHeight).Within(.002f));
                    Assert.That(normal.y, Is.GreaterThan(0f));
                    Assert.That(world.TryGetTerrainSurface(point, out var surface), Is.True);
                    Assert.That(surface.GroundHeight, Is.EqualTo(height).Within(.002f));
                    Assert.That(world.TrySnapToTerrain(point, out var snapped), Is.True);
                    Assert.That(snapped.y, Is.EqualTo(height).Within(.002f));
                    var footprintStatus = world.QueryTerrainFootprint(footprint, out var resident);
                    Assert.That(footprintStatus, Is.EqualTo(TerrainFootprintQueryStatus.Complete),
                        $"At {point:R}: {resident.TerrainArea:R} m² terrain and {resident.UnknownArea:R} m² unknown"
                            + $" out of {resident.RequestedArea:R} m².");
                    Assert.That(resident.IsDryLand, Is.True);
                    Assert.That(resident.RequestedArea, Is.EqualTo(400d).Within(.000001d));
                    Assert.That(resident.TerrainArea, Is.EqualTo(resident.RequestedArea).Within(.000001d));
                    Assert.That(height, Is.InRange(resident.MinimumHeight, resident.MaximumHeight));
                    Assert.That(world.IsShipFootprintClear(footprint, 0f, 1f), Is.False);
                    var old = point == first ? far : first;
                    Assert.That(world.HasActiveTerrainColliderAt(old), Is.False);
                    Assert.That(world.TryGetAccurateTerrainSurface(old, out _, out _), Is.False);
                }

                world.PrepareStreamingAt(sea);
                world.UpdateDesertStreaming();
                Assert.That(world.LoadedDesertSectionCount, Is.Zero);
                Assert.That(world.DesertColliderCount, Is.Zero);
            }
            finally { Object.DestroyImmediate(host); }
        }

        private static TerrainFootprint Footprint(Vector3 centre) =>
            new TerrainFootprint(new Vector2(centre.x, centre.z), new Vector2(20f, 20f), 17f);
    }
}
