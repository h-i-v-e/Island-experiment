using System;
using System.Collections;
using System.IO;
using System.Linq;
using Motu.Islands;
using Motu.Settings;
using Motu.Towns;
using NUnit.Framework;
using UnityEngine;
using UnityEditor;
using UnityEngine.TestTools;
using Object = UnityEngine.Object;

namespace Motu.Tests
{
    public sealed class CoastalTownAdapterTests
    {
        [TestCase("no_paved_road_approach")]
        [TestCase("no_usable_explorer_berth")]
        public void MissingCapitalPierDoesNotSupplyAWheatClearance(string reason)
        {
            var town = new TownPreparedData();
            TownNative.ApplyCapitalPierReport(town, $"{{\"pier\":null,\"reason\":\"{reason}\"}}");
            Assert.That(town.pierDiagnostic, Is.EqualTo(reason));
            Assert.That(town.pier, Is.Null);
        }

        [Test]
        public void PreparedCapitalPierKeepsItsWheatClearance()
        {
            var town = new TownPreparedData();
            TownNative.ApplyCapitalPierReport(town,
                "{\"pier\":{\"id\":\"capital-pier-test\",\"berth\":{\"position\":[10,20,0]},"
                + "\"clearance\":{\"centre\":[12,24],\"half_extents\":[3,4],\"yaw\":0.5}},\"reason\":\"\"}");
            Assert.That(town.pier.clearance.centre, Is.EqualTo(new[] { 12f, 24f }));
            Assert.That(town.pier.clearance.half_extents, Is.EqualTo(new[] { 3f, 4f }));
        }

        [TestCase(true)]
        [TestCase(false)]
        public void SettlementPierTriesTheCapitalThenBuiltVillagesUntilOneFits(bool capitalFits)
        {
            var capital = PierSite("capital", 1);
            var empty = PierSite("village", 0);
            var firstVillage = PierSite("village", 1);
            var secondVillage = PierSite("village", 1);
            var thirdVillage = PierSite("village", 1);
            var town = new TownPreparedData
            {
                settlements = new[] { empty, firstVillage, secondVillage, thirdVillage, capital },
            };
            var attempted = new System.Collections.Generic.List<TownSettlement>();
            TownNative.PrepareSettlementPier(town, settlement =>
            {
                attempted.Add(settlement);
                return settlement == (capitalFits ? capital : secondVillage)
                    ? "{\"pier\":{\"id\":\"test-pier\",\"berth\":{\"position\":[10,20,0]}},\"reason\":\"\"}"
                    : "{\"pier\":null,\"reason\":\"no_usable_explorer_berth\"}";
            }, _ => throw new AssertionException("A settlement pier already fits."));
            Assert.That(attempted, Is.EqualTo(capitalFits
                ? new[] { capital }
                : new[] { capital, firstVillage, secondVillage }));
            Assert.That(town.pier.id, Is.EqualTo("test-pier"));
            Assert.That(town.pier.site, Is.EqualTo(capitalFits ? TownPierSite.Capital : TownPierSite.Village));
        }

        [TestCase(true)]
        [TestCase(false)]
        public void CoastalPierRunsAfterTheLastSettlementCandidate(bool hasSettlements)
        {
            var capital = PierSite("capital", 1);
            var village = PierSite("village", 1);
            var town = new TownPreparedData
            {
                settlements = hasSettlements ? new[] { village, capital } : null,
            };
            var attempted = new System.Collections.Generic.List<TownSettlement>();
            TownNative.PrepareSettlementPier(town, settlement =>
            {
                attempted.Add(settlement);
                return "{\"pier\":null,\"reason\":\"no_usable_explorer_berth\"}";
            }, centre =>
            {
                Assert.That(attempted, Is.EqualTo(hasSettlements ? new[] { capital, village } : Array.Empty<TownSettlement>()));
                Assert.That(centre, Is.EqualTo(hasSettlements ? capital.centre : null));
                return "{\"pier\":{\"id\":\"coastal-test\",\"berth\":{\"position\":[10,20,0]}},\"reason\":\"\"}";
            });
            Assert.That(town.pier.id, Is.EqualTo("coastal-test"));
            Assert.That(town.pier.site, Is.EqualTo(TownPierSite.Coast));
        }

        [Test]
        public void PierProximityCountsBuiltSettlementsWithinOneHundredHorizontalMetres()
        {
            var landhead = new[] { 0f, 0f, 0f };
            var empty = PierSite("village", 0);
            var capital = PierSite("capital", 1);
            capital.centre = new[] { 100.1f, 0f };
            var town = new TownPreparedData { settlements = new[] { empty, capital } };
            Assert.That(TownNative.HasSettlementNearPier(town, landhead), Is.False);
            capital.centre[0] = 100f;
            Assert.That(TownNative.HasSettlementNearPier(town, landhead), Is.True);
            capital.centre[0] = 120f;
            town.instances = new[] { new TownInstance { position = new[] { 60f, 80f, 34f } } };
            Assert.That(TownNative.HasSettlementNearPier(town, landhead), Is.True);
        }

        [Test]
        public void PierVillageKeepsExistingBuildingAndSupportIndices()
        {
            var town = new TownPreparedData
            {
                pier = new TownCapitalPier(),
                prototypes = new[] { new TownPrototype() },
                instances = new[] { new TownInstance() },
                road_exits = new[] { new TownRoadExit() },
                settlements = new[] { PierSite("capital", 1) },
                supports = new TownMesh { positions = new float[9], indices = new[] { 0, 1, 2 } },
            };
            var village = new TownPreparedData
            {
                clearance_json = "[]",
                pier_access_connected = true,
                prototypes = new[] { new TownPrototype() },
                instances = new[] { new TownInstance() },
                road_exits = new[] { new TownRoadExit() },
                settlements = new[] { PierSite("village", 1) },
                supports = new TownMesh { positions = new float[9], indices = new[] { 0, 2, 1 } },
            };

            TownNative.MergePierVillage(town, village);

            Assert.That(town.pier.site, Is.EqualTo(TownPierSite.Village));
            Assert.That(town.pier.settlement, Is.SameAs(town.settlements[1]));
            Assert.That(town.pier.settlement.IsPierVillage, Is.True);
            Assert.That(town.pier.access_connected, Is.True);
            Assert.That(town.road_exits.Select(exit => exit.settlement_index), Is.EqualTo(new[] { 0, 1 }));
            Assert.That(town.instances.Select(instance => instance.settlement_index), Is.EqualTo(new[] { 0, 1 }));
            Assert.That(town.instances.Select(instance => instance.prototype_index), Is.EqualTo(new[] { 0, 1 }));
            Assert.That(town.supports.indices, Is.EqualTo(new[] { 0, 1, 2, 3, 5, 4 }));
        }

        [TestCase(false)]
        [TestCase(true)]
        public void PierVillageUsesTheFirstPopulatedFoundationMaterial(bool existingStone)
        {
            var town = JsonUtility.FromJson<TownPreparedData>(existingStone
                ? "{\"support_material\":{\"slot\":\"foundation\",\"albedo_png\":\"town stone\"}}"
                : "{\"support_material\":null}");
            town.pier = new TownCapitalPier();
            var village = new TownPreparedData
            {
                instances = new[] { new TownInstance() },
                settlements = new[] { PierSite("village", 1) },
                support_material = new TownMaterial { slot = "foundation", albedo_png = "village stone" },
            };
            var expected = existingStone ? town.support_material : village.support_material;

            TownNative.MergePierVillage(town, village);

            Assert.That(town.support_material, Is.SameAs(expected));
        }

        private static TownSettlement PierSite(string kind, int buildings) =>
            new TownSettlement { kind = kind, building_count = buildings, centre = new[] { 10f, 10f }, mouth = new[] { 10f, 0f } };

        [TestCase("Towns/TownBuilding")]
        [TestCase("Towns/TownRoad")]
        public void PackagedTownShadersImportWithoutErrors(string path)
        {
            var shader = Resources.Load<Shader>(path);
            Assert.That(shader, Is.Not.Null);
            Assert.That(ShaderUtil.ShaderHasError(shader), Is.False);
        }
        [Test]
        public void DefaultCatalogueContainsCathedralAndCopiesBuildingStudioRecipes()
        {
            var catalogue = Resources.Load<TownRecipeCatalogue>("Towns/DefaultTownCatalogue");
            Assert.That(catalogue, Is.Not.Null);
            Assert.That(catalogue.Entries.Length, Is.EqualTo(4));
            Assert.That(catalogue.Entries[0].placement, Is.EqualTo(TownPlacement.Centre));
            Assert.That(catalogue.Entries[0].minimumCount, Is.EqualTo(1));
            Assert.That(catalogue.CaptureJson(), Does.Contain("building_json").And.Contain("gothic").IgnoreCase);
        }

        [Test]
        public void CoastalSettingsUseDistinctDefaultCatalogues()
        {
            var settings = new CoastalTownSettings();
            var villages = Resources.Load<TownRecipeCatalogue>("Towns/DefaultVillageCatalogue");
            Assert.That(villages, Is.Not.Null);
            Assert.That(villages.Entries, Is.Not.Empty);
            var capital = settings.CaptureJson(out _, out var village);
            Assert.That(capital, Does.Contain("\"id\":\"cathedral\""));
            Assert.That(village, Does.Contain("\"id\":\"cottage\"").And.Not.Contain("\"id\":\"cathedral\""));
            Assert.That(village, Does.Contain("\"town_radius\":50"));
            settings.catalogue = villages;
            Assert.That(settings.CaptureJson(out _, out _), Is.EqualTo(village));
        }

        [Test]
        public void MaterialDependenciesAreCapturedPortablyAndMissingBindingsAreRejected()
        {
            var catalogue = ScriptableObject.CreateInstance<TownRecipeCatalogue>();
            var building = new TextAsset("{\"materials\":{\"wall_recipe\":\"materials/test-wall.json\"}}");
            var material = new TextAsset("{\"recipe\":\"test\"}");
            try
            {
                var serialized = new SerializedObject(catalogue);
                var entries = serialized.FindProperty("entries");
                entries.arraySize = 1;
                var entry = entries.GetArrayElementAtIndex(0);
                entry.FindPropertyRelative("id").stringValue = "test";
                entry.FindPropertyRelative("buildingRecipe").objectReferenceValue = building;
                serialized.ApplyModifiedPropertiesWithoutUndo();
                Assert.Throws<System.ArgumentException>(() => catalogue.CaptureJson());
                var dependencies = serialized.FindProperty("materialDependencies");
                dependencies.arraySize = 1;
                dependencies.GetArrayElementAtIndex(0).FindPropertyRelative("referencePath").stringValue = "materials/test-wall.json";
                dependencies.GetArrayElementAtIndex(0).FindPropertyRelative("recipe").objectReferenceValue = material;
                serialized.ApplyModifiedPropertiesWithoutUndo();
                var json = catalogue.CaptureJson(out var captured);
                Assert.That(captured.Length, Is.EqualTo(1));
                Assert.That(captured[0].json, Is.EqualTo(material.text));
                Assert.That(json, Does.Contain(captured[0].fileName).And.Not.Contain("materials/test-wall.json"));
            }
            finally { Object.DestroyImmediate(catalogue); Object.DestroyImmediate(building); Object.DestroyImmediate(material); }
        }

        [Test]
        public void SettlementCataloguesShareIdenticalMaterialFilesAndKeepDistinctContentForTheSamePath()
        {
            var capital = ScriptableObject.CreateInstance<TownRecipeCatalogue>();
            var village = ScriptableObject.CreateInstance<TownRecipeCatalogue>();
            var building = new TextAsset("{\"materials\":{\"wall_recipe\":\"wall.json\"}}");
            var material = new TextAsset("{\"recipe\":\"stone\"}");
            var otherMaterial = new TextAsset("{\"recipe\":\"wood\"}");
            try
            {
                SetMaterialBinding(capital, building, material);
                SetMaterialBinding(village, building, material);
                var settings = new CoastalTownSettings { capitalCatalogue = capital, villageCatalogue = village };
                var capitalJson = settings.CaptureJson(out var dependencies, out var villageJson);
                Assert.That(dependencies.Length, Is.EqualTo(1));
                Assert.That(capitalJson, Is.EqualTo(villageJson));

                SetMaterialBinding(village, building, otherMaterial);
                capitalJson = settings.CaptureJson(out dependencies, out villageJson);
                Assert.That(dependencies.Length, Is.EqualTo(2));
                Assert.That(capitalJson, Is.Not.EqualTo(villageJson));
                Assert.That(dependencies[0].fileName, Is.Not.EqualTo(dependencies[1].fileName));
            }
            finally
            {
                Object.DestroyImmediate(capital);
                Object.DestroyImmediate(village);
                Object.DestroyImmediate(building);
                Object.DestroyImmediate(material);
                Object.DestroyImmediate(otherMaterial);
            }
        }

        private static void SetMaterialBinding(TownRecipeCatalogue catalogue, TextAsset building, TextAsset material)
        {
            var serialized = new SerializedObject(catalogue);
            var entries = serialized.FindProperty("entries");
            entries.arraySize = 1;
            var entry = entries.GetArrayElementAtIndex(0);
            entry.FindPropertyRelative("id").stringValue = "house";
            entry.FindPropertyRelative("buildingRecipe").objectReferenceValue = building;
            var dependencies = serialized.FindProperty("materialDependencies");
            dependencies.arraySize = 1;
            dependencies.GetArrayElementAtIndex(0).FindPropertyRelative("referencePath").stringValue = "wall.json";
            dependencies.GetArrayElementAtIndex(0).FindPropertyRelative("recipe").objectReferenceValue = material;
            serialized.ApplyModifiedPropertiesWithoutUndo();
        }

        [Test]
        public void CanonicalCoastalSectionsShareTownSeedAndRecipe()
        {
            var factoryRoot = new GameObject("Town request test");
            try
            {
                var island = factoryRoot.AddComponent<SingleIsland>();
                island.GenerationSettings.TerrainShape = IslandTerrainShape.CoastalStrip;
                var first = island.CreateIslandGenerationRequest(Vector2Int.zero);
                var second = new IslandGenerationRequest(first.RandomSeed,
                    new Vector2Int(first.Generation.CoastalSectionCount, 0), first.Profile, first.MaterialColours);
                Assert.That(first.TownRecipeJson, Is.EqualTo(second.TownRecipeJson));
                Assert.That(first.VillageRecipeJson, Is.EqualTo(second.VillageRecipeJson).And.Not.Null);
                Assert.That(first.TownSeed, Is.EqualTo(second.TownSeed));
                island.TownSettings.enabled = false;
                var disabled = island.CreateIslandGenerationRequest(Vector2Int.zero);
                Assert.That(disabled.TownRecipeJson, Is.Null);
                Assert.That(disabled.VillageRecipeJson, Is.Null);
            }
            finally { Object.DestroyImmediate(factoryRoot); }
        }

        [Test]
        public void TownRoadHorizonPrefersItsOwnRecipeAndKeepsTheBaseCache()
        {
            var root = new GameObject("Town road horizon test");
            var villages = Object.Instantiate(Resources.Load<TownRecipeCatalogue>("Towns/DefaultVillageCatalogue"));
            var cache = Path.Combine(Path.GetTempPath(), "motu-town-horizon-" + Guid.NewGuid().ToString("N"));
            try
            {
                var factory = root.AddComponent<SingleIsland>();
                factory.GenerationSettings.TerrainShape = IslandTerrainShape.CoastalStrip;
                factory.GenerationSettings.UseSnapshotCache = true;
                factory.GenerationSettings.SnapshotCacheDirectory = cache;
                var roads = factory.CreateIslandGenerationRequest(Vector2Int.zero);
                Assert.That(roads.TownRecipeJson, Does.Contain("\"roads\":"));
                Assert.That(roads.TownRoadHorizonPath, Is.Not.Null);
                Assert.That(roads.TownRoadHorizonPath, Is.Not.EqualTo(IslandHorizonCache.PathFor(roads.SnapshotPath)));

                var baseMesh = HorizonMesh(2);
                Assert.That(IslandHorizonCache.TrySave(roads.SnapshotPath, baseMesh, 1024 * 1024), Is.True);
                Assert.That(IslandPreparationPipeline.PrepareHorizon(roads, default).vertices[0].y, Is.EqualTo(2));

                Assert.That(IslandHorizonCache.TrySave(roads.TownRoadHorizonPath, HorizonMesh(1), 1024 * 1024), Is.True);
                Assert.That(IslandPreparationPipeline.PrepareHorizon(roads, default).vertices[0].y, Is.EqualTo(1));

                factory.TownSettings.roads.half_width = 4f;
                var wider = factory.CreateIslandGenerationRequest(Vector2Int.zero);
                Assert.That(wider.TownRoadHorizonPath, Is.Not.EqualTo(roads.TownRoadHorizonPath));
                Assert.That(wider.SnapshotPath, Is.EqualTo(roads.SnapshotPath));
                Assert.That(IslandPreparationPipeline.PrepareHorizon(wider, default).vertices[0].y, Is.EqualTo(2));

                factory.TownSettings.villageCatalogue = villages;
                villages.Settings.building_gap += 1f;
                var villageChange = factory.CreateIslandGenerationRequest(Vector2Int.zero);
                Assert.That(villageChange.TownRecipeJson, Is.EqualTo(wider.TownRecipeJson));
                Assert.That(villageChange.TownRoadHorizonPath, Is.Not.EqualTo(wider.TownRoadHorizonPath));
                Assert.That(villageChange.SnapshotPath, Is.EqualTo(wider.SnapshotPath));

                factory.TownSettings.roadsEnabled = false;
                var disabled = factory.CreateIslandGenerationRequest(Vector2Int.zero);
                Assert.That(disabled.TownRecipeJson, Does.Not.Contain("\"roads\":"));
                Assert.That(disabled.VillageRecipeJson, Does.Not.Contain("\"roads\":"));
                Assert.That(disabled.TownRoadHorizonPath, Is.Null);
                Assert.That(IslandPreparationPipeline.PrepareHorizon(disabled, default).vertices[0].y, Is.EqualTo(2));
            }
            finally
            {
                Object.DestroyImmediate(root);
                Object.DestroyImmediate(villages);
                if (Directory.Exists(cache)) Directory.Delete(cache, true);
            }
        }

        private static IslandPreparedMesh HorizonMesh(float height) => new IslandPreparedMesh(
            new[] { Vector3.up * height, Vector3.right, Vector3.forward }, Array.Empty<Vector3>(),
            new[] { 0, 2, 1 }, Array.Empty<Vector2>(), Array.Empty<Color>(), Array.Empty<Vector2>());

        [TestCase(2000f), TestCase(1000f)]
        public void AdapterPreservesMetreScaleWindingAndSharedPrototypeResources(float worldSize)
        {
            var owner = new GameObject("Town adapter test");
            try
            {
                var triangle = new TownMesh {
                    positions = new[] { 0f, 0f, 0f, 1f, 0f, 0f, 0f, 1f, 0f },
                    normals = new[] { 0f, 0f, 1f, 0f, 0f, 1f, 0f, 0f, 1f },
                    uvs = new[] { 0f, 0f, 1f, 0f, 0f, 1f }, indices = new[] { 0, 1, 2 }
                };
                TownLod Lod() => new TownLod { parts = new[] { new TownPart { material = "wall", mesh = triangle } } };
                var data = new TownPreparedData {
                    prototypes = new[] { new TownPrototype { entry_id = "test", hash = "shared", lods = new[] { Lod(), Lod(), Lod() },
                        doors = new[] { new TownDoorData { id = "entrance", hinge = new[] { 0f, 0f, 0f }, mesh = triangle,
                            closed_angle = 0.25f, swing_angle = 1.5f, width = 1f, height = 2f, thickness = 0.1f } },
                        colliders = new[] { new TownBox { min = new[] { 0f, 0f, 0f }, max = new[] { 1f, 2f, 3f } } } } },
                    instances = new[] {
                        new TownInstance { position = new[] { 1010f, 1020f, 3f }, prototype_index = 0 },
                        new TownInstance { position = new[] { 1040f, 1050f, 5f }, prototype_index = 0 }
                    }, supports = triangle
                };
                var town = TownRenderer.Install(owner.transform, data, worldSize);
                Assert.That(town.BuildingCount, Is.EqualTo(2));
                var first = town.transform.GetChild(1);
                var second = town.transform.GetChild(2);
                Assert.That(first.localPosition, Is.EqualTo(new Vector3(10f, 3f, 20f)));
                Assert.That(first.position, Is.EqualTo(new Vector3(10f, 3f, 20f) * (worldSize / 2000f)));
                Assert.That(first.GetComponentInChildren<MeshFilter>().sharedMesh,
                    Is.SameAs(second.GetComponentInChildren<MeshFilter>().sharedMesh));
                Assert.That(first.GetComponentInChildren<MeshRenderer>().sharedMaterial,
                    Is.SameAs(second.GetComponentInChildren<MeshRenderer>().sharedMaterial));
                var mesh = first.GetComponentInChildren<MeshFilter>().sharedMesh;
                Assert.That(mesh.triangles, Is.EqualTo(new[] { 0, 2, 1 }));
                Assert.That(Vector3.Cross(mesh.vertices[2] - mesh.vertices[0], mesh.vertices[1] - mesh.vertices[0]),
                    Is.EqualTo(Vector3.up));
                Assert.That(first.GetComponent<BoxCollider>().size, Is.EqualTo(new Vector3(1f, 3f, 2f)));
                Assert.That(town.GetComponentsInChildren<MeshCollider>().Length, Is.EqualTo(1));
                Assert.That(first.GetComponent<LODGroup>().GetLODs().Length, Is.EqualTo(3));
                var door = first.GetComponentInChildren<TownDoor>();
                door.Toggle();
                Assert.That(door.DoorId, Is.EqualTo("entrance"));
                Assert.That(Quaternion.Angle(door.transform.localRotation,
                    Quaternion.Euler(0f, -1.75f * Mathf.Rad2Deg, 0f)), Is.LessThan(0.001f));
            }
            finally { Object.DestroyImmediate(owner); }
        }

        [Test]
        public void TogglingDoorUpdatesPassageCollisionBeforeTheNextPhysicsStep()
        {
            var hinge = new GameObject("Shop entrance");
            try
            {
                var door = hinge.AddComponent<TownDoor>();
                door.Initialize(new TownDoorData { id = "entrance", swing_angle = Mathf.PI / 2f });
                var leaf = hinge.AddComponent<BoxCollider>();
                leaf.center = new Vector3(.5f, 1f, 0f);
                leaf.size = new Vector3(1f, 2f, .05f);
                Physics.SyncTransforms();
                var throughEntrance = new Ray(new Vector3(.5f, 1f, -1f), Vector3.forward);
                Assert.That(leaf.Raycast(throughEntrance, out _, 2f), Is.True);

                door.Toggle();
                Assert.That(leaf.Raycast(throughEntrance, out _, 2f), Is.False);
                door.Toggle();
                Assert.That(leaf.Raycast(throughEntrance, out _, 2f), Is.True);
            }
            finally { Object.DestroyImmediate(hinge); }
        }

        [Test]
        public void EitherLeafSwingsBothHalvesOfAPairedDoor()
        {
            var port = new GameObject("Port hinge").AddComponent<TownDoor>();
            var starboard = new GameObject("Starboard hinge").AddComponent<TownDoor>();
            try
            {
                ConfigureLeaf(port, starboard, 105f);
                ConfigureLeaf(starboard, port, -105f);

                port.Toggle();
                Assert.That(port.IsOpen && starboard.IsOpen, Is.True);
                Assert.That(Quaternion.Angle(port.transform.localRotation, Quaternion.Euler(0, 105f, 0)), Is.LessThan(.01f));
                Assert.That(Quaternion.Angle(starboard.transform.localRotation, Quaternion.Euler(0, -105f, 0)), Is.LessThan(.01f));

                starboard.Toggle();
                Assert.That(port.IsOpen || starboard.IsOpen, Is.False);
                Assert.That(port.transform.localRotation, Is.EqualTo(Quaternion.identity));
                Assert.That(starboard.transform.localRotation, Is.EqualTo(Quaternion.identity));
            }
            finally
            {
                Object.DestroyImmediate(port.gameObject);
                Object.DestroyImmediate(starboard.gameObject);
            }
        }

        [UnityTest, Timeout(60000)]
        public IEnumerator AnimatedDoorReversesFromEitherLeafAndCarriesItsColliders()
        {
            yield return new EnterPlayMode();
            var ship = new GameObject("Moving deck");
            var port = new GameObject("Port").AddComponent<TownDoor>();
            var starboard = new GameObject("Starboard").AddComponent<TownDoor>();
            float previousStep = Time.captureDeltaTime;
            try
            {
                Time.captureDeltaTime = 1f / 60f;
                port.transform.SetParent(ship.transform, false);
                starboard.transform.SetParent(ship.transform, false);
                starboard.transform.localPosition = Vector3.right * 1.4f;
                ConfigureLeaf(port, starboard, 105f, .55f);
                ConfigureLeaf(starboard, port, -105f, .55f);
                var left = port.gameObject.AddComponent<BoxCollider>();
                var right = starboard.gameObject.AddComponent<BoxCollider>();
                left.size = right.size = new Vector3(.7f, 1.8f, .05f);
                left.center = new Vector3(.35f, .9f, 0f);
                right.center = new Vector3(-.35f, .9f, 0f);

                float Angle() => Mathf.DeltaAngle(0f, port.transform.localEulerAngles.y);
                void CheckPose()
                {
                    Assert.That(Mathf.DeltaAngle(0f, starboard.transform.localEulerAngles.y), Is.EqualTo(-Angle()).Within(.01f));
                    foreach (var leaf in new[] { left, right })
                    {
                        var origin = leaf.transform.TransformPoint(leaf.center + Vector3.forward * .5f);
                        Assert.That(leaf.Raycast(new Ray(origin, -leaf.transform.forward), out var hit, 1f), Is.True);
                        Assert.That(hit.distance, Is.EqualTo(.475f).Within(.002f));
                    }
                }

                port.Toggle();
                Assert.That(port.IsOpen && starboard.IsOpen, Is.True);
                Assert.That(Angle(), Is.EqualTo(0f));
                ship.transform.SetPositionAndRotation(new Vector3(8f, 3f, -7f), Quaternion.Euler(4f, 23f, -5f));
                float until = Time.time + .275f;
                while (Time.time < until) yield return null;
                float openingAngle = Angle();
                Assert.That(openingAngle, Is.InRange(38f, 68f));
                CheckPose();

                starboard.Toggle();
                Assert.That(port.IsOpen || starboard.IsOpen, Is.False);
                Assert.That(Angle(), Is.EqualTo(openingAngle).Within(.001f));
                until = Time.time + .15f;
                while (Time.time < until) yield return null;
                float closingAngle = Angle();
                Assert.That(closingAngle, Is.InRange(1f, openingAngle - 1f));
                CheckPose();

                port.Toggle();
                Assert.That(Angle(), Is.EqualTo(closingAngle).Within(.001f));
                until = Time.time + .60f;
                while (Time.time < until) yield return null;
                Assert.That(Angle(), Is.EqualTo(105f).Within(.001f));
                CheckPose();

                starboard.Toggle();
                until = Time.time + .15f;
                while (Time.time < until) yield return null;
                Assert.That(Angle(), Is.InRange(1f, 100f));
                port.SetOpen(false);
                Assert.That(Angle(), Is.EqualTo(0f).Within(.001f));
                CheckPose();
            }
            finally
            {
                Time.captureDeltaTime = previousStep;
                Object.DestroyImmediate(ship);
            }
            yield return new ExitPlayMode();
        }

        private static void ConfigureLeaf(TownDoor hinge, TownDoor other, float degrees, float seconds = 0f)
        {
            var data = new SerializedObject(hinge);
            data.FindProperty("swingDegrees").floatValue = degrees;
            data.FindProperty("swingSeconds").floatValue = seconds;
            data.FindProperty("pairedLeaf").objectReferenceValue = other;
            data.ApplyModifiedPropertiesWithoutUndo();
        }

        [Test]
        public void WeatheredTownMaterialsFollowTheirIslandDirtColour()
        {
            var owner = new GameObject("Town weathering palette test");
            try
            {
                var mesh = new TownMesh {
                    positions = new[] { 0f, 0f, 0f, 1f, 0f, 0f, 0f, 1f, 0f },
                    normals = new[] { 0f, 0f, 1f, 0f, 0f, 1f, 0f, 0f, 1f },
                    uvs = new[] { 0f, 0f, 1f, 0f, 0f, 1f }, indices = new[] { 0, 1, 2 },
                };
                var grub = new[] { .6f, .3f, 1.5f, 1.25f, .07f, .05f, .03f, 1f,
                    .1f, .2f, .05f, 1f, 1f, 2f, 3f, 0f, .18f, .35f, 0f, 0f };
                var lod = new TownLod { parts = new[] { new TownPart { material = "wall", mesh = mesh } } };
                var start = new[] { 1000f, 1000f, 0f };
                var end = new[] { 1020f, 1000f, 0f };
                var data = new TownPreparedData {
                    prototypes = new[] { new TownPrototype { entry_id = "church", is_church = true,
                        lods = new[] { lod, lod, lod }, materials = new[] { new TownMaterial { slot = "wall", grub_uniform = grub } } } },
                    instances = new[] { new TownInstance { position = start } },
                    supports = mesh, support_material = new TownMaterial { grub_uniform = grub },
                    bridgePlan = new TownBridgePlan { bridges = new[] { new TownBridge { id = "Test bridge",
                        start = start, end = end, masonry = mesh, dressing = mesh, deck = mesh,
                        coarse_masonry = mesh, coarse_deck = mesh, collision = mesh } } },
                    pier = new TownCapitalPier { id = "Test pier", start = start, end = end, width = 4f,
                        timber = mesh, stone = mesh, metal = mesh, coarse_timber = mesh, coarse_stone = mesh,
                        collision = mesh, navigation = mesh,
                        berth = new TownPierBerthDefinition { position = end, approach = end, heading = new[] { 1f, 0f } } },
                };
                var firstColour = new Color(.53f, .27f, .16f);
                var secondColour = new Color(.32f, .23f, .48f);
                var first = TownRenderer.Install(owner.transform, data, 2000f, terrainDirtColour: firstColour);
                var second = TownRenderer.Install(owner.transform, data, 2000f, terrainDirtColour: secondColour);
                var preview = TownRenderer.Install(owner.transform, data, 2000f);

                Material[] Weathered(TownRenderer town) => town.GetComponentsInChildren<MeshRenderer>(true)
                    .Select(renderer => renderer.sharedMaterial).Distinct()
                    .Where(material => material.GetVector("_Grub0").x > 0f).ToArray();
                void CheckIsland(TownRenderer town, Color dirt)
                {
                    var expected = (Vector4)(QualitySettings.activeColorSpace == ColorSpace.Linear ? dirt.linear : dirt);
                    var materials = Weathered(town);
                    Assert.That(materials.Select(material => material.name),
                        Is.EquivalentTo(new[] { "church wall", "Town foundation", "Town pier timber", "Town pier stone" }));
                    foreach (var material in materials)
                        Assert.That(material.GetVector("_Grub1"), Is.EqualTo(expected), material.name);
                }
                CheckIsland(first, firstColour);
                CheckIsland(second, secondColour);
                var previewMaterials = Weathered(preview);
                Assert.That(previewMaterials.Single(material => material.name == "church wall").GetVector("_Grub1"),
                    Is.EqualTo(new Vector4(.07f, .05f, .03f, 1f)));
                Assert.That(previewMaterials.Single(material => material.name == "Town pier timber").GetVector("_Grub1"),
                    Is.EqualTo(new Vector4(.082f, .059f, .037f, 1f)));
                var support = previewMaterials.Single(material => material.name == "Town foundation");
                var pierStone = previewMaterials.Single(material => material.name == "Town pier stone");
                for (var index = 0; index < 5; index++)
                    Assert.That(pierStone.GetVector("_Grub" + index), Is.EqualTo(support.GetVector("_Grub" + index)));
            }
            finally { Object.DestroyImmediate(owner); }
        }

        [Test]
        public void CapitalInspectionUsesItsOwnFrontageWhenVillageIsFirst()
        {
            var owner = new GameObject("Settlement adapter test");
            try
            {
                var data = new TownPreparedData {
                    prototypes = new[] { new TownPrototype { entry_id = "test",
                        lods = new[] { new TownLod { parts = Array.Empty<TownPart>() } } } },
                    mouth = new[] { 1050f, 1000f },
                    settlements = new[] {
                        new TownSettlement { kind = "village", river_index = 2, building_count = 1,
                            centre = new[] { 300f, 400f } },
                        new TownSettlement { kind = "capital", river_index = 1, building_count = 1,
                            centre = new[] { 1050f, 1040f } },
                        new TownSettlement { kind = "village", river_index = 3, skipped_count = 2,
                            mouth = new[] { 1300f, 1000f } }
                    },
                    instances = new[] {
                        new TownInstance { position = new[] { 300f, 400f, 5f }, settlement_index = 0, entry_id = "village-test",
                            frontage = new TownFrontage { street_edge = new[] { 310f, 410f, 5f } } },
                        new TownInstance { position = new[] { 1050f, 1040f, 6f }, settlement_index = 1,
                            frontage = new TownFrontage { street_edge = new[] { 1060f, 1040f, 6f } } }
                    }
                };
                var town = TownRenderer.Install(owner.transform, data, 2000f);
                Assert.That(town.SettlementCount, Is.EqualTo(2));
                Assert.That(town.RoadFrontageCount, Is.EqualTo(2));
                Assert.That(town.transform.Find("Village (river 2)/village-test").position,
                    Is.EqualTo(new Vector3(-700f, 5f, -600f)));
                Assert.That(town.transform.Find("Capital (river 1)/test").position,
                    Is.EqualTo(new Vector3(50f, 6f, 40f)));
                Assert.That(town.transform.Find("Village (river 3)").position,
                    Is.EqualTo(new Vector3(300f, 0f, 0f)));
                Assert.That(town.InspectionLocalPosition, Is.EqualTo(new Vector3(60f, 6f, 40f)));
            }
            finally { Object.DestroyImmediate(owner); }
        }

        [Test]
        public void RiverlessOutputCreatesNoTownObjects()
        {
            var owner = new GameObject("Riverless town test");
            try
            {
                Assert.That(TownRenderer.Install(owner.transform, new TownPreparedData(), 2000f), Is.Null);
                Assert.That(owner.transform.childCount, Is.Zero);
            }
            finally { Object.DestroyImmediate(owner); }
        }
    }
}
