using System;
using System.Collections;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Threading;
using Motu.Interop;
using Motu.Islands;
using Motu.Navigation;
using Motu.Settings;
using Motu.Towns;
using NUnit.Framework;
using UnityEditor.PackageManager;
using UnityEngine;
using UnityEngine.AI;
using UnityEngine.TestTools;
using Object = UnityEngine.Object;

namespace Motu.Editor
{
    public sealed class BuildingEntryNavigationTests
    {
        private const float GroundHeight = 2f;
        private const float RaisedThreshold = .75f;
        private static readonly string[] RecipeIds = { "simple-shack", "small-shop", "parish-church" };
        private static readonly Lazy<TownPrototype[]> Prototypes = new Lazy<TownPrototype[]>(GeneratePrototypes);

        [UnityTest, Category("NativeIntegration")]
        public IEnumerator GeneratedGroundFloorsConnectThroughTheirEntrances()
        {
            var host = CreateHost();
            try
            {
                var data = new TownPreparedData
                {
                    prototypes = Prototypes.Value,
                    instances = new[]
                    {
                        Placement(0, 36f, 41f), Placement(1, 62f, 42f, 90f),
                        Placement(2, 93f, 76f, 25f), Placement(0, 36f, 86f, 145f),
                    }
                };
                var navigation = Install(host, data, out var town);
                var task = navigation.BuildAsync(Ground(), null, null, IslandPreparedCaves.Empty,
                    new IslandNavigationSettings { LogBuildStatistics = false }, CancellationToken.None);
                while (!task.IsCompleted) yield return null;
                task.GetAwaiter().GetResult();

                Assert.That(navigation.IsRegistered, Is.True);
                Assert.That(navigation.ChunkCount, Is.EqualTo(1));
                TestContext.Progress.WriteLine(
                    $"Baked {navigation.Report.buildingPrototypes} prototypes, placed {navigation.Report.buildingInstances} floors, " +
                    $"and paired {navigation.Report.buildingLinks} entrances.");
                Assert.That(navigation.Report.buildingPrototypes, Is.EqualTo(3));
                Assert.That(navigation.Report.buildingInstances, Is.EqualTo(4));
                Assert.That(navigation.Report.buildingLinks, Is.EqualTo(4));
                var filter = Query(navigation);
                var routes = town.NavigationBuildings.Select(building => FindRoute(building, filter)).ToArray();

                var church = town.NavigationBuildings.Single(building => building.Frame.name == "parish-church");
                var churchDoor = church.Prototype.Entrances.Single();
                Assert.That(churchDoor.Width, Is.GreaterThan(1.5f), "The church's paired door is one opening.");
                Assert.That(Mathf.Abs(churchDoor.Threshold.x), Is.LessThan(.35f));

                foreach (var route in routes) AssertEntrancePath(route, filter);
                for (int index = 0; index < routes.Length; index++)
                    AssertOpenDoorClearance(town.NavigationBuildings[index], routes[index]);
                AssertOnlyGroundFloor(town);

                // A pinned coastal island can keep its terrain navigation at distant LOD
                // while the town and its colliders are hidden.
                town.gameObject.SetActive(false);
                navigation.SetRegistered(true);
                Assert.That(navigation.IsRegistered, Is.True);
                foreach (var route in routes)
                {
                    Assert.That(NavMesh.SamplePosition(route.Outside, out _, .25f, filter), Is.True, route.Name);
                    Assert.That(NavMesh.SamplePosition(route.Inside, out _, .25f, filter), Is.False, route.Name);
                }
                town.gameObject.SetActive(true);
                navigation.SetRegistered(true);
                foreach (var route in routes) AssertEntrancePath(route, filter);

                navigation.SetRegistered(false);
                Assert.That(navigation.IsRegistered, Is.False);
                foreach (var route in routes)
                {
                    Assert.That(NavMesh.SamplePosition(route.Inside, out _, .2f, filter), Is.False, route.Name);
                    Assert.That(NavMesh.SamplePosition(route.Outside, out _, .2f, filter), Is.False, route.Name);
                }

                // Stage only the outdoor chunk to separate its footprint mask from the indoor surfaces.
                var exterior = NavMesh.AddNavMeshData(navigation.Data, navigation.transform.position,
                    navigation.transform.rotation);
                try
                {
                    Assert.That(exterior.valid, Is.True);
                    foreach (var route in routes)
                    {
                        Assert.That(NavMesh.SamplePosition(route.Outside, out _, .25f, filter), Is.True, route.Name);
                        Assert.That(NavMesh.SamplePosition(route.Inside, out _, .25f, filter), Is.False, route.Name);
                    }
                }
                finally { exterior.Remove(); }

                navigation.SetRegistered(true);
                Assert.That(navigation.IsRegistered, Is.True);
                foreach (var route in routes) AssertEntrancePath(route, filter);

                navigation.Dispose();
                foreach (var route in routes)
                    Assert.That(NavMesh.SamplePosition(route.Inside, out _, .2f, filter), Is.False, route.Name);
            }
            finally { Object.DestroyImmediate(host); }
        }

        [UnityTest, Category("NativeIntegration")]
        public IEnumerator RaisedThresholdWithoutFittedStairsHasNoExteriorLink()
        {
            var host = CreateHost();
            try
            {
                var navigation = Install(host, RaisedShack(), out var town);
                var task = navigation.BuildAsync(Ground(), null, null, IslandPreparedCaves.Empty,
                    new IslandNavigationSettings { LogBuildStatistics = false }, CancellationToken.None);
                while (!task.IsCompleted) yield return null;
                task.GetAwaiter().GetResult();

                Assert.That(navigation.IsRegistered, Is.True);
                Assert.That(navigation.Report.buildingLinks, Is.Zero);
                var building = town.NavigationBuildings.Single();
                var door = building.Prototype.Entrances.Single();
                var outside = door.Threshold + door.Outward * 2.2f;
                var inside = building.Frame.TransformPoint(door.Threshold - door.Outward * 1.8f);
                var exteriorProbe = building.Frame.TransformPoint(new Vector3(outside.x, -RaisedThreshold, outside.z));
                var filter = Query(navigation);
                Assert.That(NavMesh.SamplePosition(exteriorProbe, out _, .35f, filter), Is.True);
                Assert.That(NavMesh.SamplePosition(inside, out _, .25f, filter), Is.False,
                    "A detached indoor bake should not be permanently registered.");
            }
            finally { Object.DestroyImmediate(host); }
        }

        [UnityTest, Category("NativeIntegration")]
        public IEnumerator RaisedThresholdConnectsViaCombinedSupportTreads()
        {
            var host = CreateHost();
            try
            {
                var data = RaisedShack();
                var source = TownNavigationPrototype.From(data.prototypes.Single()).Entrances.Single();
                data.supports = StairMesh(data.instances.Single().position, source);
                var navigation = Install(host, data, out var town);
                var task = navigation.BuildAsync(Ground(), null, null, IslandPreparedCaves.Empty,
                    new IslandNavigationSettings { LogBuildStatistics = false }, CancellationToken.None);
                while (!task.IsCompleted) yield return null;
                task.GetAwaiter().GetResult();

                Assert.That(town.NavigationSupports.sharedMesh.triangles.Length, Is.EqualTo(30));
                Assert.That(navigation.Report.buildingLinks, Is.EqualTo(1));
                var building = town.NavigationBuildings.Single();
                var threshold = building.Frame.TransformPoint(source.Threshold);
                var outward = building.Frame.TransformDirection(source.Outward);
                var street = threshold + outward * 4.2f - Vector3.up * RaisedThreshold;
                var indoor = threshold - outward * 1.8f;
                var filter = Query(navigation);
                Assert.That(NavMesh.SamplePosition(street, out var from, .3f, filter), Is.True);
                Assert.That(NavMesh.SamplePosition(indoor, out var to, .4f, filter), Is.True);
                AssertEntrancePath(new Route(building.Frame.name, from.position, to.position,
                    threshold, outward, source.Width), filter);
            }
            finally { Object.DestroyImmediate(host); }
        }

        private static TownPreparedData RaisedShack() => new TownPreparedData
        {
            prototypes = new[] { Prototypes.Value[0] },
            instances = new[] { Placement(0, 65f, 63f, elevation: RaisedThreshold) },
        };

        private static TownMesh StairMesh(float[] placement, TownNavigationEntrance entrance)
        {
            const int treadCount = 5;
            const float treadGoing = .55f;
            const float landing = 1.25f;
            const float halfWidth = 1f;
            var positions = new List<float>();
            var normals = new List<float>();
            var triangles = new List<int>();
            var origin = TownRenderer.Vector(placement) + entrance.Threshold;
            var across = Vector3.Cross(Vector3.up, entrance.Outward);
            for (int i = 0; i < treadCount; i++)
            {
                var top = origin - Vector3.up * (i * RaisedThreshold / treadCount);
                var near = top + entrance.Outward * (i == 0 ? 0f : landing + (i - 1) * treadGoing);
                var far = top + entrance.Outward * (landing + i * treadGoing);
                var side = across * halfWidth;
                AddVertex(near - side);
                AddVertex(far - side);
                AddVertex(far + side);
                AddVertex(near + side);

                int v = i * 4;
                // Native X/Y/Z is converted to Unity X/Z/Y by the town renderer.
                triangles.AddRange(new[] { v, v + 2, v + 1, v, v + 3, v + 2 });
            }
            return new TownMesh
            {
                positions = positions.ToArray(), normals = normals.ToArray(),
                uvs = new float[treadCount * 8], indices = triangles.ToArray(),
            };

            void AddVertex(Vector3 point)
            {
                positions.AddRange(new[] { point.x, point.z, point.y });
                normals.AddRange(new[] { 0f, 0f, 1f });
            }
        }

        private static GameObject CreateHost()
        {
            var host = new GameObject("Generated building navigation test");
            host.transform.SetPositionAndRotation(new Vector3(250f, 7f, -160f), Quaternion.Euler(0f, 37f, 0f));
            return host;
        }

        private static IslandNavigation Install(GameObject host, TownPreparedData data, out TownRenderer town)
        {
            var runtime = host.AddComponent<IslandRuntime>();
            town = TownRenderer.Install(host.transform, data, 2000f, useBuildingLodBudget: true);
            runtime.SetTownRenderer(town);
            var navigationRoot = new GameObject("Island Navigation");
            navigationRoot.transform.SetParent(host.transform, false);
            return navigationRoot.AddComponent<IslandNavigation>();
        }

        private static IslandPreparedMesh Ground()
        {
            var ground = IslandNavigationTests.Ground(16, 96f);
            for (int i = 0; i < ground.vertices.Length; i++)
            {
                var point = ground.vertices[i];
                ground.vertices[i] = new Vector3(point.x + 64f, GroundHeight, point.z + 64f);
            }
            return ground;
        }

        private static TownInstance Placement(int prototype, float x, float z, float yaw = 0f, float elevation = 0f) =>
            new TownInstance
            {
                entry_id = RecipeIds[prototype], prototype_index = prototype,
                position = new[] { 1000f + x, 1000f + z, GroundHeight + elevation },
                yaw_radians = yaw * Mathf.Deg2Rad,
            };

        private static NavMeshQueryFilter Query(IslandNavigation navigation) =>
            new NavMeshQueryFilter { agentTypeID = navigation.AgentTypeId, areaMask = NavMesh.AllAreas };

        private static Route FindRoute(TownNavigationBuilding building, NavMeshQueryFilter filter)
        {
            var door = building.Prototype.Entrances.Single();
            var threshold = building.Frame.TransformPoint(door.Threshold);
            var outward = building.Frame.TransformDirection(door.Outward);
            var name = building.Frame.name;
            var outside = threshold + outward * 2.2f;
            var inside = threshold - outward * 1.8f;
            Assert.That(NavMesh.SamplePosition(outside, out var street, .4f, filter), Is.True, name + " street");
            Assert.That(NavMesh.SamplePosition(inside, out var floor, .55f, filter), Is.True, name + " ground floor");
            return new Route(name, street.position, floor.position, threshold, outward, door.Width);
        }

        private static void AssertEntrancePath(Route route, NavMeshQueryFilter filter)
        {
            var path = new NavMeshPath();
            Assert.That(NavMesh.CalculatePath(route.Outside, route.Inside, filter, path), Is.True, route.Name);
            Assert.That(path.status, Is.EqualTo(NavMeshPathStatus.PathComplete), route.Name + " entering");
            var lateralAxis = Vector3.Cross(Vector3.up, route.Outward);
            var corners = path.corners;
            var crossesDoor = false;
            for (int index = 1; index < corners.Length; index++)
            {
                var previous = corners[index - 1] - route.Threshold;
                var next = corners[index] - route.Threshold;
                var previousDepth = Vector3.Dot(previous, route.Outward);
                var nextDepth = Vector3.Dot(next, route.Outward);
                if (previousDepth < 0f || nextDepth >= 0f) continue;
                var crossing = Vector3.Lerp(previous, next, previousDepth / (previousDepth - nextDepth));
                crossesDoor |= Mathf.Abs(Vector3.Dot(crossing, lateralAxis)) <= route.Width * .5f
                    && Mathf.Abs(crossing.y) <= .4f;
            }

            Assert.That(crossesDoor, Is.True, route.Name + " path should cross at the entrance");
            Assert.That(NavMesh.CalculatePath(route.Inside, route.Outside, filter, path), Is.True, route.Name);
            Assert.That(path.status, Is.EqualTo(NavMeshPathStatus.PathComplete), route.Name + " leaving");
        }

        private static void AssertOpenDoorClearance(TownNavigationBuilding building, Route route)
        {
            var doorId = building.Prototype.Entrances.Single().DoorId;
            var door = building.Frame.GetComponentsInChildren<TownDoor>()
                .Single(leaf => leaf.DoorId == doorId).ProximityOwner;
            Assert.That(door.IsOpen, Is.False, route.Name);
            Physics.SyncTransforms();
            Assert.That(EntranceBlocked(), Is.True, route.Name + " closed leaf");
            try
            {
                door.SetOpen(true);
                Assert.That(EntranceBlocked(), Is.False, route.Name + " NPC capsule through an open leaf");
            }
            finally { door.SetOpen(false); }

            bool EntranceBlocked()
            {
                const float reach = .85f;
                const float radius = .30f;
                const float height = 1.80f;
                const float clearance = .085f;
                var front = route.Threshold + route.Outward * reach;
                return Physics.CapsuleCast(front + Vector3.up * (radius + clearance),
                    front + Vector3.up * (height - radius + clearance), radius, -route.Outward, reach * 2f,
                    Physics.DefaultRaycastLayers, QueryTriggerInteraction.Ignore);
            }
        }

        private static void AssertOnlyGroundFloor(TownRenderer town)
        {
            var vertices = NavMesh.CalculateTriangulation().vertices;
            foreach (var building in town.NavigationBuildings)
            {
                var footprint = building.Prototype.Footprint;
                var ground = building.Prototype.GroundY;
                foreach (var vertex in vertices)
                {
                    var local = building.Frame.InverseTransformPoint(vertex);
                    var point = new Vector2(local.x, local.z);
                    if (!footprint.Any(rect => rect.Contains(point))) continue;
                    Assert.That(local.y, Is.LessThan(ground + 1f),
                        building.Frame.name + " generated a roof or upper-floor polygon");
                }
            }
        }

        private static TownPrototype[] GeneratePrototypes()
        {
            // The native catalogue recipes are shared with Building Studio in this checkout.
            var package = PackageInfo.FindForAssembly(typeof(TownRenderer).Assembly);
            var recipeDirectory = Path.GetFullPath(Path.Combine(package.resolvedPath, "..", "..", "island-building", "recipes"));
            var catalogue = new RecipeCatalogue
            {
                catalogue = RecipeIds.Select(id => new RecipeEntry
                {
                    id = id,
                    building_json = File.ReadAllText(Path.Combine(recipeDirectory, id + ".json")),
                }).ToArray()
            };
            var data = TownNative.Generate(JsonUtility.ToJson(catalogue), TownPrefabBaker.PreviewInput(42));
            return RecipeIds.Select(id => data.prototypes.Single(prototype => prototype.entry_id == id)).ToArray();
        }

        [Serializable]
        private sealed class RecipeCatalogue
        {
            public int schema_version = 1;
            public RecipeEntry[] catalogue;
        }

        [Serializable]
        private sealed class RecipeEntry
        {
            public string id, building_json;
            public int min_count = 1, max_count = 1;
            public string placement = "centre";
        }

        private readonly struct Route
        {
            public Route(string name, Vector3 outside, Vector3 inside, Vector3 threshold, Vector3 outward, float width)
            {
                Name = name;
                Outside = outside;
                Inside = inside;
                Threshold = threshold;
                Outward = outward;
                Width = width;
            }

            public string Name { get; }
            public Vector3 Outside { get; }
            public Vector3 Inside { get; }
            public Vector3 Threshold { get; }
            public Vector3 Outward { get; }
            public float Width { get; }
        }
    }
}
