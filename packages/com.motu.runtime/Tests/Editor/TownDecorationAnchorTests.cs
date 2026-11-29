using System;
using System.Linq;
using Motu.Towns;
using NUnit.Framework;
using UnityEditor;
using UnityEngine;
using Object = UnityEngine.Object;

namespace Motu.Tests
{
    public sealed class TownDecorationAnchorTests
    {
        [Test]
        public void BudgetedDecorationsUseAnchorSpaceAndReuseDuringTransfers()
        {
            var owner = new GameObject("Decorated town");
            var prefab = new GameObject("Sconce");
            prefab.transform.localScale = new Vector3(1f, 2f, 3f);
            var catalogue = Catalogue("sconce", prefab, null);
            try
            {
                var town = TownRenderer.Install(owner.transform, TownData(2, Sconce("lamp", 1f),
                    Sconce("no-binding", 2f, "Sconce")), 1000f, useBuildingLodBudget: true, decorationCatalogue: catalogue);
                var buildings = town.GetComponentsInChildren<TownDecorationAnchors>();
                Assert.That(buildings.Length, Is.EqualTo(2));
                Assert.That(buildings.All(building => building.transform.Find("Sconce(Clone)") == null), Is.True);

                town.BuildingLods[0].SetLevel(0);
                var prop = buildings[0].transform.Find("Sconce(Clone)");
                Assert.That(prop != null && prop.gameObject.activeInHierarchy, Is.True);
                Assert.That(buildings[0].transform.childCount, Is.EqualTo(4), "Only the exact label should resolve.");
                Assert.That(prop.localPosition, Is.EqualTo(new Vector3(1f, 3f, 2f)));
                Assert.That(prop.localScale, Is.EqualTo(prefab.transform.localScale));
                Assert.That(Vector3.Dot(prop.up, buildings[0].transform.right), Is.EqualTo(1f).Within(0.0001f));
                Assert.That(Vector3.Dot(prop.forward, buildings[0].transform.up), Is.EqualTo(1f).Within(0.0001f));

                town.BuildingLods[0].SetLevel(1);
                Assert.That(prop.gameObject.activeSelf, Is.False);
                Assert.That(prop.parent, Is.Not.EqualTo(buildings[0].transform));
                var poolRoot = prop.parent.gameObject;
                town.BuildingLods[1].SetLevel(0);
                Assert.That(buildings[1].transform.Find("Sconce(Clone)"), Is.SameAs(prop));

                buildings[1].gameObject.SetActive(false);
                Assert.That(prop == null, Is.True, "A disabled hierarchy disposes its active lease in place.");
                buildings[1].gameObject.SetActive(true);
                Assert.That(buildings[1].transform.Find("Sconce(Clone)"), Is.Null);
                buildings[1].SendMessage("LateUpdate");
                var remounted = buildings[1].transform.Find("Sconce(Clone)");
                Assert.That(remounted, Is.Not.Null);
                town.BuildingLods[1].SetLevel(1);

                town.BuildingLods[0].SetLevel(0);
                var replacement = buildings[0].transform.Find("Sconce(Clone)");
                Assert.That(replacement, Is.SameAs(remounted));
                town.BuildingLods[0].SetLevel(1);
                Assert.That(replacement.parent.gameObject, Is.SameAs(poolRoot));
                owner.SetActive(false);
                Assert.That(poolRoot == null && replacement == null, Is.True,
                    "Disabling the last owner should dispose the scene's idle pool.");
            }
            finally
            {
                Object.DestroyImmediate(owner);
                Object.DestroyImmediate(catalogue);
                Object.DestroyImmediate(prefab);
            }
        }

        [TestCase(false, TownDecorationAxis.PositiveZ, TownDecorationAxis.PositiveY, 1f)]
        [TestCase(true, TownDecorationAxis.NegativeZ, TownDecorationAxis.Default, -1f)]
        public void SignPrefabAxesFollowTheWallAnchorAcrossPoolReuse(
            bool useOverride, TownDecorationAxis facingAxis, TownDecorationAxis forwardAxis, float facingSign)
        {
            var owner = new GameObject("Decorated sign test");
            var prefab = new GameObject("Shop sign");
            var catalogue = Catalogue("wall.sign", prefab);
            try
            {
                var serialized = new SerializedObject(catalogue);
                var binding = serialized.FindProperty("entries").GetArrayElementAtIndex(0);
                var axes = binding;
                if (useOverride)
                {
                    binding.FindPropertyRelative("facingAxis").intValue = (int)TownDecorationAxis.PositiveX;
                    var overrides = binding.FindPropertyRelative("axisOverrides");
                    overrides.arraySize = 1;
                    axes = overrides.GetArrayElementAtIndex(0);
                    axes.FindPropertyRelative("prefab").objectReferenceValue = prefab;
                }
                axes.FindPropertyRelative("facingAxis").intValue = (int)facingAxis;
                axes.FindPropertyRelative("forwardAxis").intValue = (int)forwardAxis;
                serialized.ApplyModifiedPropertiesWithoutUndo();

                // Use a turned building and a twisted wall anchor to verify composition in mount space.
                var anchor = Sconce("sign", 1f, "wall.sign");
                anchor.forward = new[] { 0f, 1f, 0f };
                var town = TownRenderer.Install(owner.transform, TownData(1, anchor), 2000f,
                    useBuildingLodBudget: true, decorationCatalogue: catalogue);
                var building = town.GetComponentInChildren<TownDecorationAnchors>().transform;
                var lod = town.BuildingLods[0];
                lod.SetLevel(0);
                var sign = building.Find("Shop sign(Clone)");
                Assert.That(sign, Is.Not.Null);
                Assert.That(sign.localPosition, Is.EqualTo(new Vector3(1f, 3f, 2f)));
                Assert.That(Vector3.Dot(sign.forward * facingSign, building.right), Is.EqualTo(1f).Within(0.0001f));
                Assert.That(Vector3.Dot(sign.up, building.forward), Is.EqualTo(1f).Within(0.0001f));

                lod.SetLevel(1);
                lod.SetLevel(0);
                Assert.That(building.Find("Shop sign(Clone)"), Is.SameAs(sign));
                Assert.That(Vector3.Dot(sign.forward * facingSign, building.right), Is.EqualTo(1f).Within(0.0001f));
                Assert.That(Vector3.Dot(sign.up, building.forward), Is.EqualTo(1f).Within(0.0001f));
            }
            finally
            {
                Object.DestroyImmediate(owner);
                Object.DestroyImmediate(catalogue);
                Object.DestroyImmediate(prefab);
            }
        }

        [Test]
        public void PooledDecorationsReceiveTheirBuildingAndAnchorSeedsBeforeEachEnable()
        {
            var owner = new GameObject("Town with seeded decorations");
            var prefab = new GameObject("Sconce");
            var group = new GameObject("Plain group");
            group.transform.SetParent(prefab.transform, false);
            var child = new GameObject("Seeded child");
            child.transform.SetParent(group.transform, false);
            child.AddComponent<TownDecorationSeedProbe>();
            var catalogue = Catalogue("sconce", prefab);
            try
            {
                var town = TownRenderer.Install(owner.transform, TownData(2, Sconce("first", 1f), Sconce("second", 2f)),
                    2000f, useBuildingLodBudget: true, decorationCatalogue: catalogue);
                var buildings = town.GetComponentsInChildren<TownDecorationAnchors>();
                town.BuildingLods[0].SetLevel(0);
                var first = MountedProbes(buildings[0], 1);
                var originalSeeds = first.Select(probe => probe.Seeds).ToArray();

                town.BuildingLods[0].SetLevel(1);
                Assert.That(first.All(probe => !probe.gameObject.activeInHierarchy), Is.True);
                town.BuildingLods[1].SetLevel(0);
                var second = MountedProbes(buildings[1], 2);
                Assert.That(second, Is.EquivalentTo(first), "Both instances should transfer through the pool.");
                Assert.That(second[0].Seeds.root, Is.Not.EqualTo(originalSeeds[0].root));
                Assert.That(second.Select(probe => probe.Seeds.local).Intersect(originalSeeds.Select(seed => seed.local)),
                    Is.Empty, "Each building should have its own anchor locals.");

                town.BuildingLods[1].SetLevel(1);
                town.BuildingLods[0].SetLevel(0);
                var remounted = MountedProbes(buildings[0], 3);
                Assert.That(remounted, Is.EquivalentTo(first));
                Assert.That(remounted.Select(probe => probe.Seeds), Is.EqualTo(originalSeeds),
                    "Returning to a placement should restore each anchor's original seeds.");
            }
            finally
            {
                Object.DestroyImmediate(owner);
                Object.DestroyImmediate(catalogue);
                Object.DestroyImmediate(prefab);
            }
        }

        [Test]
        public void ReorderingAnchorsPreservesTheVariantAtEachPlacedMount()
        {
            var owner = new GameObject("Decorated town variants");
            var variants = new[] { new GameObject("Iron"), new GameObject("Copper") };
            var catalogue = Catalogue("sconce", variants);
            try
            {
                var original = TownRenderer.Install(owner.transform, TownData(8, Sconce("first", 1f), Sconce("second", 2f)),
                    2000f, useBuildingLodBudget: true, decorationCatalogue: catalogue);
                var reordered = TownRenderer.Install(owner.transform, TownData(8, Sconce("second", 2f), Sconce("first", 1f)),
                    2000f, useBuildingLodBudget: true, decorationCatalogue: catalogue);

                var chosen = Variants(original);
                Assert.That(chosen.Distinct().Count(), Is.EqualTo(variants.Length));
                Assert.That(Variants(reordered), Is.EqualTo(chosen));
            }
            finally
            {
                Object.DestroyImmediate(owner);
                Object.DestroyImmediate(catalogue);
                foreach (var variant in variants) Object.DestroyImmediate(variant);
            }
        }

        [Test]
        public void StandaloneDecorationsRentOnlyAtTheClosestCameraLevel()
        {
            var owner = new GameObject("Standalone decoration test");
            var prefab = new GameObject("Sconce");
            var catalogue = Catalogue("sconce", prefab);
            var lodBias = QualitySettings.lodBias;
            var maximumLod = QualitySettings.maximumLODLevel;
            try
            {
                QualitySettings.lodBias = 1f;
                QualitySettings.maximumLODLevel = 0;
                var town = TownRenderer.Install(owner.transform, TownData(0, Sconce("lamp", 1f)), 2000f,
                    includeUnplacedPrototypes: true);
                var building = Object.Instantiate(town.SharedPrototypes[0], owner.transform, false);
                var anchors = building.GetComponent<TownDecorationAnchors>();
                var group = building.GetComponent<LODGroup>();
                group.size = 2f;
                group.localReferencePoint = Vector3.zero;
                anchors.ConfigureBaked(catalogue, "42", "test");

                var observer = new GameObject("Camera").AddComponent<Camera>();
                observer.transform.SetParent(owner.transform, false);
                observer.enabled = false;
                observer.fieldOfView = 60f;
                observer.transform.localPosition = Vector3.back * 20f;
                anchors.UpdateCameraLevel(observer);
                Assert.That(building.transform.Find("Sconce(Clone)"), Is.Null);

                observer.transform.localPosition = Vector3.back * 2f;
                anchors.UpdateCameraLevel(observer);
                var prop = building.transform.Find("Sconce(Clone)");
                Assert.That(prop != null && prop.gameObject.activeInHierarchy, Is.True);

                observer.orthographic = true;
                observer.orthographicSize = 4f;
                anchors.UpdateCameraLevel(observer);
                Assert.That(prop.gameObject.activeSelf, Is.False);
                observer.orthographicSize = 2f;
                anchors.UpdateCameraLevel(observer);
                Assert.That(building.transform.Find("Sconce(Clone)"), Is.SameAs(prop));
                anchors.UpdateCameraLevel(null);
                Assert.That(prop.gameObject.activeSelf, Is.False);

                anchors.UpdateCameraLevel(observer);
                group.SetLODs(Array.Empty<LOD>());
                anchors.UpdateCameraLevel(observer);
                Assert.That(prop.gameObject.activeSelf, Is.False);
            }
            finally
            {
                QualitySettings.lodBias = lodBias;
                QualitySettings.maximumLODLevel = maximumLod;
                Object.DestroyImmediate(owner);
                Object.DestroyImmediate(catalogue);
                Object.DestroyImmediate(prefab);
            }
        }

        [Test]
        public void PreviewUsesRuntimeSeedsAndKeepsTrialOverridesOnTheSelectedAnchor()
        {
            const uint seed = 0xc1234567;
            var owner = new GameObject("Decoration preview");
            var preview = owner.AddComponent<BuildingDecorationPreview>();
            var variants = new[] { new GameObject("Iron"), new GameObject("Silver"), new GameObject("Gold") };
            var trial = new GameObject("Trial");
            var catalogue = Catalogue("sconce", variants);
            try
            {
                foreach (var prefab in variants) prefab.AddComponent<TownDecorationSeedProbe>();
                trial.AddComponent<TownDecorationSeedProbe>();
                var catalogueSettings = new SerializedObject(catalogue);
                var themes = catalogueSettings.FindProperty("buildingThemes");
                themes.arraySize = 1;
                var bindings = themes.GetArrayElementAtIndex(0).FindPropertyRelative("bindings");
                bindings.arraySize = 1;
                var sconce = bindings.GetArrayElementAtIndex(0);
                sconce.FindPropertyRelative("label").stringValue = "sconce";
                var themed = sconce.FindPropertyRelative("prefabs");
                themed.arraySize = 2;
                themed.GetArrayElementAtIndex(0).objectReferenceValue = variants[1];
                themed.GetArrayElementAtIndex(1).objectReferenceValue = variants[2];
                catalogueSettings.ApplyModifiedPropertiesWithoutUndo();
                preview.Catalogue = catalogue;
                var settings = new SerializedObject(preview);
                settings.FindProperty("buildingSeed").longValue = seed;
                settings.ApplyModifiedPropertiesWithoutUndo();
                preview.SetBuilding(TownData(0, Sconce("first", 1f), Sconce("left", 2f)).prototypes[0]);

                GameObject Seeded(int index)
                {
                    uint local = TownDecorationAnchors.AnchorSeed(seed, preview.Anchors[index].Id);
                    return catalogue.SelectPrefab("sconce", local, catalogue.SelectBuildingTheme(seed)).prefab;
                }

                void Check(uint? variant, GameObject trialPrefab, Quaternion? axes, GameObject expectedFirst)
                {
                    Assert.That(preview.ShowDecorations(0, variant, trialPrefab, axes), Is.EqualTo(2));
                    var probes = owner.GetComponentsInChildren<TownDecorationSeedProbe>();
                    Assert.That(probes.Length, Is.EqualTo(2));
                    for (var i = 0; i < probes.Length; i++)
                    {
                        var anchor = preview.Anchors[i];
                        var local = TownDecorationAnchors.AnchorSeed(seed, anchor.Id);
                        Assert.That(probes[i].Seeds, Is.EqualTo((unchecked((int)seed), unchecked((int)local))));
                        Assert.That(probes[i].SeededWhileActive, Is.False);
                        Assert.That(probes[i].name, Is.EqualTo((i == 0 ? expectedFirst : Seeded(i)).name + "(Clone)"));
                        var rotation = i == 0 && axes.HasValue ? anchor.LocalRotation * axes.Value : anchor.LocalRotation;
                        Assert.That(Quaternion.Angle(probes[i].transform.localRotation, rotation), Is.LessThan(0.1f));
                    }
                }

                Assert.That(Seeded(0), Is.Not.EqualTo(Seeded(1)));
                Check(null, null, null, Seeded(0));
                Check(0, null, null, variants[0]);
                Check(0, trial, Quaternion.Euler(0f, 90f, 0f), trial);
                Check(null, null, null, Seeded(0));
            }
            finally
            {
                Object.DestroyImmediate(owner);
                Object.DestroyImmediate(catalogue);
                Object.DestroyImmediate(trial);
                foreach (var variant in variants) Object.DestroyImmediate(variant);
            }
        }

        private static TownDecorationSeedProbe[] MountedProbes(TownDecorationAnchors building, int mountCount)
        {
            var probes = building.transform.Cast<Transform>().OrderBy(mount => mount.localPosition.x)
                .Select(mount => mount.GetComponentInChildren<TownDecorationSeedProbe>())
                .Where(probe => probe != null).ToArray();
            Assert.That(probes.Length, Is.EqualTo(2));
            foreach (var probe in probes)
            {
                Assert.That(probe.SeedCount, Is.EqualTo(mountCount));
                Assert.That(probe.EnableCount, Is.EqualTo(mountCount));
                Assert.That(probe.SeedCountAtEnable, Is.EqualTo(mountCount));
                Assert.That(probe.SeededWhileActive, Is.False);
            }
            Assert.That(probes[1].Seeds.root, Is.EqualTo(probes[0].Seeds.root));
            Assert.That(probes[1].Seeds.local, Is.Not.EqualTo(probes[0].Seeds.local));
            return probes;
        }

        private static string[] Variants(TownRenderer town)
        {
            foreach (var lod in town.BuildingLods) lod.SetLevel(0);
            return town.GetComponentsInChildren<TownDecorationAnchors>().SelectMany(building =>
                building.transform.Cast<Transform>().Where(child => child.name.EndsWith("(Clone)", StringComparison.Ordinal))
                    .OrderBy(child => child.localPosition.x).Select(child => child.name)).ToArray();
        }

        private static TownDecorationCatalogue Catalogue(string label, params GameObject[] prefabs)
        {
            var catalogue = ScriptableObject.CreateInstance<TownDecorationCatalogue>();
            var serialized = new SerializedObject(catalogue);
            var entries = serialized.FindProperty("entries");
            entries.arraySize = 1;
            var entry = entries.GetArrayElementAtIndex(0);
            entry.FindPropertyRelative("label").stringValue = label;
            var variants = entry.FindPropertyRelative("prefabs");
            variants.arraySize = prefabs.Length;
            for (var index = 0; index < prefabs.Length; index++)
                variants.GetArrayElementAtIndex(index).objectReferenceValue = prefabs[index];
            serialized.ApplyModifiedPropertiesWithoutUndo();
            return catalogue;
        }

        private static TownDecorationAnchorData Sconce(string id, float x, string label = "sconce") => new()
        {
            id = id, label = label, position = new[] { x, 2f, 3f },
            normal = new[] { 1f, 0f, 0f }, forward = new[] { 0f, 0f, 1f },
        };

        private static TownPreparedData TownData(int count, params TownDecorationAnchorData[] anchors)
        {
            var triangle = new TownMesh
            {
                positions = new[] { 0f, 0f, 0f, 1f, 0f, 0f, 0f, 1f, 0f },
                normals = new[] { 0f, 0f, 1f, 0f, 0f, 1f, 0f, 0f, 1f },
                uvs = new[] { 0f, 0f, 1f, 0f, 0f, 1f }, indices = new[] { 0, 1, 2 },
            };
            var lod = new TownLod { parts = new[] { new TownPart { material = "wall", mesh = triangle } } };
            return new TownPreparedData
            {
                seed = "42",
                prototypes = new[] { new TownPrototype
                {
                    entry_id = "test", lods = new[] { lod, lod, lod }, decoration_anchors = anchors,
                } },
                instances = Enumerable.Range(0, count).Select(index => new TownInstance
                {
                    position = new[] { 1000f + 8f * index, 1000f, 3f }, yaw_radians = 1.2f,
                }).ToArray(),
            };
        }
    }
}
