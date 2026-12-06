using Motu.Towns;
using NUnit.Framework;
using UnityEditor;
using UnityEngine;

namespace Motu.Tests
{
    public sealed class TownRoadDecorationCatalogueTests
    {
        [Test]
        public void CapturesRoadLabelsInOrderAndMeasuresChildClearanceAroundTheAuthoredPivot()
        {
            var cart = new GameObject("Cart");
            var catalogue = ScriptableObject.CreateInstance<TownDecorationCatalogue>();
            try
            {
                cart.transform.SetPositionAndRotation(new Vector3(15, 4, -2), Quaternion.Euler(0, 30, 0));
                cart.transform.localScale = new Vector3(2, 1, 3);
                var child = GameObject.CreatePrimitive(PrimitiveType.Cube);
                Object.DestroyImmediate(child.GetComponent<BoxCollider>());
                child.transform.SetParent(cart.transform, false);
                child.transform.SetLocalPositionAndRotation(new Vector3(3, 2, 0), Quaternion.Euler(0, 90, 0));
                child.transform.localScale = new Vector3(2, 1, 1);
                var box = cart.AddComponent<BoxCollider>();
                box.center = new Vector3(-2, 1, 0);
                box.size = new Vector3(1, 4, 4);

                var serialized = new SerializedObject(catalogue);
                var entries = serialized.FindProperty("entries");
                entries.arraySize = 3;
                Bind(entries, 0, "Town_Road", cart);
                Bind(entries, 1, "town_road", cart, TownDecorationAxis.PositiveX);
                Bind(entries, 2, "cart_track", cart);
                serialized.ApplyModifiedPropertiesWithoutUndo();

                var variants = catalogue.CaptureRoadsideVariants(out var footprints);
                Assert.That(variants, Has.Length.EqualTo(2));
                Assert.That(footprints, Has.Length.EqualTo(2));
                Assert.That(footprints[0].index, Is.Zero);
                Assert.That(footprints[0].kind, Is.Zero);
                Assert.That(footprints[0].half_length, Is.EqualTo(7f).Within(.001f));
                Assert.That(footprints[0].half_width, Is.EqualTo(6f).Within(.001f));
                Assert.That(footprints[1].index, Is.EqualTo(1));
                Assert.That(footprints[1].kind, Is.EqualTo(1));
                Assert.That(footprints[1].half_length, Is.EqualTo(6f).Within(.001f));
                Assert.That(footprints[1].half_width, Is.EqualTo(7f).Within(.001f));
                Assert.That(variants[0].Prefab, Is.SameAs(cart));
                Assert.That(variants[0].LocalScale, Is.EqualTo(cart.transform.localScale));
                Assert.That(variants[0].GroundOffset, Is.Zero);
                Assert.That(Vector3.Dot(variants[0].RotationOffset * Vector3.right, Vector3.forward), Is.GreaterThan(.999f));
            }
            finally
            {
                Object.DestroyImmediate(catalogue);
                Object.DestroyImmediate(cart);
            }
        }

        [Test]
        public void AuthoredFootprintUsesMountedMetresAndPivotHeight()
        {
            var prefab = new GameObject("Authored hay pile");
            try
            {
                prefab.transform.localScale = Vector3.one * 2f;
                var authored = prefab.AddComponent<TownRoadDecorationFootprint>();
                authored.halfLength = 2.5f;
                authored.halfWidth = 1.2f;
                authored.groundOffset = -.15f;
                Assert.That(TownRoadDecorationFootprint.TryCapture(prefab, Quaternion.identity, out var size, out var offset), Is.True);
                Assert.That(size, Is.EqualTo(new Vector2(1.2f, 2.5f)));
                Assert.That(offset, Is.EqualTo(-.15f));
            }
            finally { Object.DestroyImmediate(prefab); }
        }

        [Test]
        public void ColliderFootprintAllowsChildYawAndIgnoresVisualOverhang()
        {
            var prefab = new GameObject("Tree");
            try
            {
                var canopy = GameObject.CreatePrimitive(PrimitiveType.Cube);
                canopy.transform.SetParent(prefab.transform, false);
                canopy.transform.localScale = new Vector3(10f, 1f, 10f);
                canopy.GetComponent<BoxCollider>().isTrigger = true;
                var trunk = new GameObject("Trunk");
                trunk.transform.SetParent(prefab.transform, false);
                trunk.transform.localPosition = new Vector3(1f, 0f, 0f);
                trunk.AddComponent<CapsuleCollider>().radius = .5f;
                trunk.SetActive(false);
                var footprint = prefab.AddComponent<TownRoadDecorationFootprint>();
                footprint.useColliderFootprint = true;

                Assert.That(TownRoadDecorationFootprint.TryCapture(prefab, Quaternion.identity, out var size, out _), Is.True);
                var radius = Mathf.Sqrt(1.5f * 1.5f + .5f * .5f);
                Assert.That(size.x, Is.EqualTo(radius).Within(.001f));
                Assert.That(size.y, Is.EqualTo(radius).Within(.001f));
            }
            finally { Object.DestroyImmediate(prefab); }
        }

        [Test]
        public void OrientationSettingsArePerPrefabAcrossBothRoadLabels()
        {
            var cart = GameObject.CreatePrimitive(PrimitiveType.Cube);
            var hay = GameObject.CreatePrimitive(PrimitiveType.Cube);
            var catalogue = ScriptableObject.CreateInstance<TownDecorationCatalogue>();
            try
            {
                var serialized = new SerializedObject(catalogue);
                var entries = serialized.FindProperty("entries");
                entries.arraySize = 3;
                Bind(entries, 0, "town_road", cart);
                Bind(entries, 1, "cart_track", cart);
                Bind(entries, 2, "cart_track", hay);

                var orientations = serialized.FindProperty("roadsidePrefabOrientations");
                orientations.arraySize = 1;
                var entry = orientations.GetArrayElementAtIndex(0);
                entry.FindPropertyRelative("prefab").objectReferenceValue = cart;
                entry.FindPropertyRelative("randomizeRotationAroundUp").boolValue = true;
                entry.FindPropertyRelative("alignUpToGroundNormal").boolValue = true;
                serialized.ApplyModifiedPropertiesWithoutUndo();

                catalogue.CaptureRoadsideVariants(out var footprints);
                Assert.That(footprints, Has.Length.EqualTo(3));
                Assert.That(footprints[0].random_yaw && footprints[0].align_to_normal, Is.True);
                Assert.That(footprints[1].random_yaw && footprints[1].align_to_normal, Is.True);
                Assert.That(footprints[2].random_yaw || footprints[2].align_to_normal, Is.False);
            }
            finally
            {
                Object.DestroyImmediate(catalogue);
                Object.DestroyImmediate(cart);
                Object.DestroyImmediate(hay);
            }
        }

        private static void Bind(SerializedProperty entries, int index, string label, GameObject prefab,
            TownDecorationAxis forward = TownDecorationAxis.Default)
        {
            var entry = entries.GetArrayElementAtIndex(index);
            entry.FindPropertyRelative("label").stringValue = label;
            entry.FindPropertyRelative("forwardAxis").enumValueIndex = (int)forward;
            var prefabs = entry.FindPropertyRelative("prefabs");
            prefabs.arraySize = 1;
            prefabs.GetArrayElementAtIndex(0).objectReferenceValue = prefab;
        }
    }
}
