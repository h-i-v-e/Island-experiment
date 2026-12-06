using Motu.Islands;
using Motu.Settings;
using Motu.Streaming;
using Motu.Towns;
using Motu.World;
using System;
using System.Collections;
using System.Reflection;
using NUnit.Framework;
using UnityEngine;
using Object = UnityEngine.Object;

namespace Motu.Tests
{
    public sealed class CoastalStripLodTests
    {
        private const BindingFlags PrivateInstance = BindingFlags.Instance | BindingFlags.NonPublic;

        [TestCase(false)]
        [TestCase(true)]
        public void AdjacentResidentAndCachedCoastalSectionsSinkAndRiseIndependently(bool inlandSouth)
        {
            var parent = new GameObject("Coastal mixed LOD test");
            IslandRuntime runtime = null;
            try
            {
                runtime = IslandRuntime.Create(IslandDescriptor.Request(42, Vector2Int.zero, null), parent.transform);
                var coast = new Vector3(4000f, 12f, -20000f);
                var rotation = inlandSouth ? new Quaternion(0f, 1f, 0f, 0f) : Quaternion.identity;
                runtime.transform.SetPositionAndRotation(coast, rotation);
                runtime.InstallLod3(Quad(), 400f, IslandTerrainShape.CoastalStrip);
                MarkActive(runtime);
                var farRoot = new GameObject("Adjacent disk-backed horizon");
                farRoot.transform.SetParent(parent.transform, false);
                farRoot.transform.SetPositionAndRotation(coast + Vector3.right * 2000f, rotation);
                var horizon = farRoot.AddComponent<IslandHorizonRenderer>();
                horizon.Initialize(Quad(), 400f, IslandTerrainShape.CoastalStrip);
                var nearMesh = runtime.GetComponentInChildren<MeshFilter>(true).transform;
                var farRenderer = horizon.GetComponentInChildren<MeshRenderer>();
                var offshore = inlandSouth ? Vector3.forward : Vector3.back;
                foreach (var sample in new (float Along, float Offshore, float Resident, float Cached)[]
                {
                    (0f, 0f, 0f, 0f),
                    (-1500f, 0f, 0f, .5f),
                    (-3500f, 0f, .5f, 1f),
                    (-5100f, 0f, 1f, 1f),
                    (-2500f, 3000f, .5f, 1f),
                    (-1500f, 0f, 0f, .5f),
                    (0f, 0f, 0f, 0f),
                })
                {
                    var viewer = coast + Vector3.right * sample.Along + offshore * sample.Offshore;
                    runtime.SetViewPosition(viewer);
                    horizon.SetViewPosition(viewer, true, IslandRuntime.DefaultLod3DistanceMetres);
                    Assert.That(nearMesh.position.y, Is.EqualTo(coast.y - 400f * sample.Resident).Within(.001f));
                    Assert.That(farRenderer.transform.position.y,
                        Is.EqualTo(coast.y - 400f * sample.Cached).Within(.001f));
                    Assert.That(runtime.IsLod3Visible, Is.EqualTo(sample.Resident > 0f && sample.Resident < 1f));
                    Assert.That(farRenderer.enabled, Is.EqualTo(sample.Cached < 1f));
                    Assert.That(runtime.transform.position, Is.EqualTo(coast));
                }
            }
            finally
            {
                runtime?.Dispose();
                Object.DestroyImmediate(parent);
            }
        }

        [Test]
        public void OriginalIslandHorizonsRetainTheirDistanceSubmersion()
        {
            var host = new GameObject("Island horizon default regression");
            try
            {
                var horizon = host.AddComponent<IslandHorizonRenderer>();
                horizon.Initialize(Quad(), 400f);
                horizon.SetViewPosition(Vector3.right * 2500f, true, 1000f);
                Assert.That(horizon.GetComponentInChildren<MeshFilter>(true).transform.localPosition.y,
                    Is.EqualTo(-200f).Within(.001f));
            }
            finally { Object.DestroyImmediate(host); }
        }

        [Test]
        public void HighBackCornersRetainDetailedTerrainAndCollisionUntilLeavingTheCoastFootprint()
        {
            var parent = new GameObject("Coastal corner collision test");
            IslandRuntime runtime = null;
            try
            {
                runtime = IslandRuntime.Create(IslandDescriptor.Request(42, Vector2Int.zero, null), parent.transform);
                runtime.InstallLod3(Quad(), 400f, IslandTerrainShape.CoastalStrip);
                var terrain = new GameObject("Installed terrain collider fixture");
                terrain.transform.SetParent(runtime.transform, false);
                runtime.SetTerrainStreamer(terrain.AddComponent<TerrainTileStreamer>());
                var support = terrain.AddComponent<BoxCollider>();
                support.center = new Vector3(980f, 440f, 980f);
                support.size = new Vector3(20f, 2f, 20f);
                var town = new GameObject("Installed coastal settlement");
                town.transform.SetParent(runtime.transform, false);
                runtime.SetTownRenderer(town.AddComponent<TownRenderer>());
                // Native preparation is exercised separately; this fixture isolates
                // the active runtime's LOD/collider residency decision.
                MarkActive(runtime);
                var viewer = new Vector3(980f, 442f, 980f);
                Assert.That(viewer.magnitude, Is.GreaterThan(IslandRuntime.DefaultLod3DistanceMetres));
                runtime.SetViewPosition(viewer);
                AssertSupport(support, true);
                Assert.That(town.activeInHierarchy, Is.True);
                Assert.That(runtime.IsLod3Visible, Is.False);
                runtime.SetViewPosition(new Vector3(3500f, 442f, 980f));
                AssertSupport(support, false);
                Assert.That(town.activeInHierarchy, Is.False);
                Assert.That(runtime.IsLod3Visible, Is.True);
                runtime.SetViewPosition(viewer);
                AssertSupport(support, true);
                Assert.That(town.activeInHierarchy, Is.True);
                Assert.That(runtime.IsLod3Visible, Is.False);
            }
            finally
            {
                runtime?.Dispose();
                Object.DestroyImmediate(parent);
            }
        }

        [TestCase(-1f, 0f)]
        [TestCase(0f, 1f)]
        public void FullySubmergedSectionUnloadsAndOnlyQueuesAgainWhenWithinApproachRange(float x, float z)
        {
            var host = new GameObject("Coastal residency test");
            host.SetActive(false);
            try
            {
                var manager = host.AddComponent<IslandWorldManager>();
                var environment = host.AddComponent<WorldEnvironmentController>();
                var managerType = typeof(IslandWorldManager);
                managerType.GetField("worldEnvironment", PrivateInstance).SetValue(manager, environment);
                var direction = new Vector3(x, 0f, z);
                managerType.GetField("smoothedVelocity", PrivateInstance).SetValue(manager, direction * 30f);
                var settings = new IslandGenerationSettings { TerrainShape = IslandTerrainShape.CoastalStrip };
                var profile = new IslandGenerationProfile(settings, new IslandRiverSettings(), new IslandForestSettings(),
                    new IslandReedSettings(), new IslandFernSettings(), new IslandRenderingSettings(), null,
                    towns: new CoastalTownSettings { enabled = false });
                var request = IslandGenerationRequest.FromOwnedProfile(42, new Vector2Int(0, -2), profile,
                    default, coastalInlandSouth: true);
                var entry = Activator.CreateInstance(managerType.GetNestedType("IslandRuntimeEntry", BindingFlags.NonPublic),
                    PrivateInstance, null, new object[] { request }, null);
                ((IDictionary)managerType.GetField("managedIslands", PrivateInstance).GetValue(manager))
                    .Add(request.IslandGridPosition, entry);

                var generator = (IslandGenerator)managerType.GetMethod("EnsureGenerator", PrivateInstance)
                    .Invoke(manager, new[] { entry });
                var runtime = IslandRuntime.Create(request.Descriptor, generator.transform);
                var sinkDepth = IslandRuntime.HorizonSinkDepth(request.Generation);
                runtime.InstallLod3(Quad(), sinkDepth, IslandTerrainShape.CoastalStrip);
                MarkActive(runtime);
                typeof(IslandGenerator).GetField("islandRuntime", PrivateInstance).SetValue(generator, runtime);
                managerType.GetMethod("InstallHorizon", PrivateInstance).Invoke(manager, new[] { entry, Quad() });
                var horizon = host.GetComponentInChildren<IslandHorizonRenderer>(true);
                var update = managerType.GetMethod("UpdateResidencyAndFocus", PrivateInstance);
                var corridor = managerType.GetMethod("IsInsideGenerationCorridor", PrivateInstance);
                var query = managerType.GetField("lastQueryPosition", PrivateInstance);
                var forecast = managerType.GetField("projectedGenerationPosition", PrivateInstance);
                var centre = generator.transform.position;
                var mid = centre + direction * 3500f;
                query.SetValue(manager, mid);
                forecast.SetValue(manager, mid);
                update.Invoke(manager, new object[] { mid });
                Assert.That(generator.HasRuntime, Is.True);
                Assert.That(runtime.GetComponentInChildren<MeshFilter>(true).transform.position.y,
                    Is.EqualTo(centre.y - sinkDepth * .5f).Within(.001f));

                var far = centre + direction * 5100f;
                query.SetValue(manager, far);
                forecast.SetValue(manager, far);
                update.Invoke(manager, new object[] { far });
                Assert.That(generator.HasRuntime, Is.False, "Large velocity preload margins must still release a fully submerged coast.");
                Assert.That(horizon == null, Is.True);
                Assert.That(corridor.Invoke(manager, new[] { entry, (object)0f }), Is.EqualTo(false));

                forecast.SetValue(manager, mid);
                Assert.That(corridor.Invoke(manager, new[] { entry, (object)0f }), Is.EqualTo(true),
                    "Travel back toward shore may prepare the coast before it rises.");
            }
            finally { Object.DestroyImmediate(host); }
        }

        private static void MarkActive(IslandRuntime runtime)
        {
            typeof(IslandRuntime).GetProperty("State", PrivateInstance).SetValue(runtime, IslandRuntimeState.Active);
            runtime.gameObject.SetActive(true);
        }

        private static void AssertSupport(BoxCollider support, bool expected)
        {
            Physics.SyncTransforms();
            var ray = new Ray(new Vector3(980f, 460f, 980f), Vector3.down);
            Assert.That(support.gameObject.activeInHierarchy, Is.EqualTo(expected));
            var hitSupport = Physics.Raycast(ray, out var hit, 30f) && hit.collider == support;
            Assert.That(hitSupport, Is.EqualTo(expected));
        }

        [Test]
        public void CoastalResidencyContainsExtremeHighBackFacesButStillUnloadsFarAerialTravel()
        {
            var generation = new IslandGenerationSettings
            {
                TerrainShape = IslandTerrainShape.CoastalStrip,
                MaximumHeightMetres = 1000f,
                CoastalSeamRidgeHeightMetres = 1000f,
                ContinentalNoiseStrength = 0f,
                DetailNoiseStrength = 0f,
            };
            Assert.That(IslandWorldManager.CoastalDetailDistance(generation, new Vector3(1000f, 2000f, 1000f)), Is.Zero,
                "Standing on the maximum-height seam ridge must retain the detail runtime.");
            Assert.That(IslandWorldManager.CoastalDetailDistance(generation, new Vector3(1100f, 2000f, 1000f)),
                Is.EqualTo(100f).Within(.001f));
            Assert.That(IslandWorldManager.CoastalDetailDistance(generation, new Vector3(0f, 6000f, 0f)),
                Is.GreaterThan(1800f), "A distant aerial viewer must still release detailed coast runtimes.");
        }

        [Test]
        public void StrongFineNoiseRetainsDeepBayTerrainWithoutDisablingVerticalUnloading()
        {
            var generation = new IslandGenerationSettings
            {
                TerrainShape = IslandTerrainShape.CoastalStrip,
                MaximumHeightMetres = 1000f,
                ContinentalNoiseStrength = 0f,
                DetailNoiseStrength = 4f,
                LandMassOffset = -2f,
                SeabedDepthDistanceRatio = 1f,
            };
            Assert.That(IslandWorldManager.CoastalDetailDistance(generation, new Vector3(980f, -6000f, 980f)), Is.Zero,
                "The stronger fine field and final seabed drop must fit inside coastal residency bounds.");
            Assert.That(IslandWorldManager.CoastalDetailDistance(generation, new Vector3(980f, -10000f, 980f)),
                Is.GreaterThan(1800f), "A viewer far beneath the bay must still release detailed terrain.");
        }

        private static IslandPreparedMesh Quad() => new IslandPreparedMesh(
            new[] { new Vector3(-1000f, 8f, -1000f), new Vector3(1000f, 8f, -1000f),
                new Vector3(-1000f, 8f, 1000f), new Vector3(1000f, 8f, 1000f) },
            new[] { Vector3.up, Vector3.up, Vector3.up, Vector3.up },
            new[] { 0, 2, 1, 1, 2, 3 },
            new Vector2[4], new Color[4], new Vector2[4]);
    }
}
