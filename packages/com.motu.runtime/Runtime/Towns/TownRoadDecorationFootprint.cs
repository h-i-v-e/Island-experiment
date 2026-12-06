using Motu.Streaming;
using UnityEngine;

namespace Motu.Towns
{
    [DisallowMultipleComponent]
    [AddComponentMenu("Motu/Town Road Decoration Footprint")]
    public sealed class TownRoadDecorationFootprint : MonoBehaviour
    {
        [Tooltip("Fit solid colliders around the pivot, allowing for any child yaw. Uses the authored clearance when no supported solid colliders are present.")]
        public bool useColliderFootprint;
        [Tooltip("Clearance from the prefab pivot along the road in mounted metres, including its root scale.")]
        [Min(0.01f)] public float halfLength = 1f;
        [Tooltip("Clearance from the prefab pivot across the road in mounted metres, including its root scale.")]
        [Min(0.01f)] public float halfWidth = .5f;
        [Tooltip("Height of the mounted prefab pivot above the ground in metres. Zero places the pivot on the ground.")]
        public float groundOffset;

        internal static bool TryCapture(GameObject prefab, Quaternion rotation, out Vector2 halfSize, out float offset)
        {
            if (prefab.TryGetComponent<TownRoadDecorationFootprint>(out var specified))
            {
                halfSize = new Vector2(specified.halfWidth, specified.halfLength);
                if (specified.useColliderFootprint && Measure(prefab, rotation, collidersOnly: true) is Bounds colliders)
                    halfSize = Vector2.one * HalfExtents(colliders).magnitude;
                offset = specified.groundOffset;
            }
            else
            {
                // The authored root pivot sits on the ground. Children only determine clearance.
                halfSize = HalfExtents(Measure(prefab, rotation).GetValueOrDefault());
                offset = 0f;
            }
            return halfSize.x > 0f && float.IsFinite(halfSize.x)
                && halfSize.y > 0f && float.IsFinite(halfSize.y) && float.IsFinite(offset);
        }

        private static Vector2 HalfExtents(Bounds bounds) =>
            new Vector2(Mathf.Max(-bounds.min.x, bounds.max.x), Mathf.Max(-bounds.min.z, bounds.max.z));

        private static Bounds? Measure(GameObject prefab, Quaternion rotation, bool collidersOnly = false)
        {
            // The pool installs the prefab with its captured axes and scale, replacing root position/rotation.
            var mount = Matrix4x4.TRS(Vector3.zero, rotation, prefab.transform.localScale) * prefab.transform.worldToLocalMatrix;
            Bounds? measured = null;
            if (!collidersOnly)
            {
                foreach (var filter in prefab.GetComponentsInChildren<MeshFilter>(true))
                    if (filter.sharedMesh != null) Include(filter.transform, filter.sharedMesh.bounds);
                foreach (var skin in prefab.GetComponentsInChildren<SkinnedMeshRenderer>(true))
                    if (skin.sharedMesh != null) Include(skin.transform, skin.localBounds);
            }
            foreach (var collider in prefab.GetComponentsInChildren<Collider>(true))
            {
                if (collidersOnly && (!collider.enabled || collider.isTrigger)) continue;
                switch (collider)
                {
                    case MeshCollider mesh when mesh.sharedMesh != null:
                        Include(mesh.transform, mesh.sharedMesh.bounds);
                        break;
                    case BoxCollider box:
                        Include(box.transform, new Bounds(box.center, box.size));
                        break;
                    case SphereCollider sphere:
                        Include(sphere.transform, new Bounds(sphere.center, Vector3.one * (2f * sphere.radius)));
                        break;
                    case CapsuleCollider capsule:
                        var size = Vector3.one * (2f * capsule.radius);
                        size[capsule.direction] = Mathf.Max(capsule.height, size[capsule.direction]);
                        Include(capsule.transform, new Bounds(capsule.center, size));
                        break;
                }
            }
            return measured;

            void Include(Transform child, Bounds localBounds)
            {
                var bounds = TerrainAreaPin.TransformBounds(mount * child.localToWorldMatrix, localBounds);
                if (measured.HasValue) bounds.Encapsulate(measured.Value);
                measured = bounds;
            }
        }
    }

    internal readonly struct TownRoadDecorationVariant
    {
        internal readonly GameObject Prefab;
        internal readonly Quaternion RotationOffset;
        internal readonly Vector3 LocalScale;
        internal readonly float GroundOffset;

        internal TownRoadDecorationVariant(GameObject prefab, Quaternion rotationOffset, Vector3 localScale, float groundOffset)
        {
            Prefab = prefab;
            RotationOffset = rotationOffset;
            LocalScale = localScale;
            GroundOffset = groundOffset;
        }
    }
}
