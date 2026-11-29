using System;
using System.Collections.Generic;
using Motu.Islands;
using UnityEngine;

namespace Motu.Towns
{
    public enum TownDecorationAxis
    {
        Default,
        [InspectorName("+X")] PositiveX,
        [InspectorName("-X")] NegativeX,
        [InspectorName("+Y")] PositiveY,
        [InspectorName("-Y")] NegativeY,
        [InspectorName("+Z")] PositiveZ,
        [InspectorName("-Z")] NegativeZ,
    }

    [Serializable]
    public sealed class TownDecorationPrefabAxes
    {
        [Tooltip("A prefab from this binding's Prefabs list.")]
        public GameObject prefab;
        [Tooltip("The prefab's local axis facing away from the surface. Default uses the label's Facing Axis.")]
        public TownDecorationAxis facingAxis;
        [Tooltip("The prefab's local axis aligned with the anchor's forward arrow. Default uses the label's Forward Axis.")]
        public TownDecorationAxis forwardAxis;

        internal static Quaternion RotationOffset(TownDecorationAxis facingAxis, TownDecorationAxis forwardAxis)
        {
            var facing = LocalDirection(facingAxis, Vector3.up);
            var forward = LocalDirection(forwardAxis, Vector3.forward);
            if (Vector3.Dot(facing, forward) != 0f)
                forward = facing.z == 0f ? Vector3.forward : Vector3.up;
            // Invert the prefab's authored frame before applying the mount frame.
            return Quaternion.Inverse(Quaternion.LookRotation(forward, facing));
        }

        private static Vector3 LocalDirection(TownDecorationAxis axis, Vector3 fallback) => axis switch
        {
            TownDecorationAxis.PositiveX => Vector3.right,
            TownDecorationAxis.NegativeX => Vector3.left,
            TownDecorationAxis.PositiveY => Vector3.up,
            TownDecorationAxis.NegativeY => Vector3.down,
            TownDecorationAxis.PositiveZ => Vector3.forward,
            TownDecorationAxis.NegativeZ => Vector3.back,
            _ => fallback,
        };
    }

    [Serializable]
    public sealed class TownDecorationBinding
    {
        [Tooltip("Exact Building Studio anchor label, or town_road / cart_track in a roadside catalogue.")]
        public string label;
        [Tooltip("By default, prefab +Y faces away from the mounting surface and +Z follows the anchor's forward arrow.")]
        public GameObject[] prefabs = Array.Empty<GameObject>();
        [Tooltip("The local axis facing away from the surface on prefabs with this label. Default is +Y.")]
        public TownDecorationAxis facingAxis;
        [Tooltip("The local axis aligned with the anchor's forward arrow. Choose a perpendicular axis. Default is +Z, or +Y when facing along Z.")]
        public TownDecorationAxis forwardAxis;
        [Tooltip("Set different axes for individual prefabs in the list above.")]
        public TownDecorationPrefabAxes[] axisOverrides = Array.Empty<TownDecorationPrefabAxes>();

        internal Quaternion RotationOffsetFor(GameObject prefab)
        {
            if (axisOverrides != null)
                foreach (var axes in axisOverrides)
                {
                    if (axes == null || axes.prefab != prefab) continue;
                    return TownDecorationPrefabAxes.RotationOffset(
                        axes.facingAxis == TownDecorationAxis.Default ? facingAxis : axes.facingAxis,
                        axes.forwardAxis == TownDecorationAxis.Default ? forwardAxis : axes.forwardAxis);
                }
            return TownDecorationPrefabAxes.RotationOffset(facingAxis, forwardAxis);
        }
    }

    [Serializable]
    public sealed class TownDecorationThemeBinding
    {
        public string label;
        [Tooltip("Choose prefabs from the catalogue entries for this label. Their mounting axes come from those entries.")]
        public GameObject[] prefabs = Array.Empty<GameObject>();

        internal bool Includes(GameObject prefab) => prefabs != null && Array.IndexOf(prefabs, prefab) >= 0;
    }

    [Serializable]
    public sealed class TownDecorationTheme
    {
        public string name;
        [Tooltip("One binding per themed anchor label. Labels shared by all buildings, such as planters, can be omitted from every theme.")]
        public TownDecorationThemeBinding[] bindings = Array.Empty<TownDecorationThemeBinding>();

        internal TownDecorationThemeBinding FindBinding(string label)
        {
            foreach (var binding in bindings ?? Array.Empty<TownDecorationThemeBinding>())
                if (binding != null && binding.label == label) return binding;
            return null;
        }
    }

    [Serializable]
    public sealed class TownRoadDecorationOrientation
    {
        [Tooltip("A prefab listed under town_road or cart_track in this catalogue.")]
        public GameObject prefab;
        [Tooltip("Give each instance a seeded random turn around its up axis. By default props face the road.")]
        public bool randomizeRotationAroundUp;
        [Tooltip("Tilt this prefab with the ground at its anchor.")]
        public bool alignUpToGroundNormal;
    }

    [CreateAssetMenu(menuName = "Motu/Town Decoration Catalogue", fileName = "TownDecorationCatalogue")]
    public sealed class TownDecorationCatalogue : ScriptableObject
    {
        [SerializeField] private TownDecorationBinding[] entries = Array.Empty<TownDecorationBinding>();
        [Tooltip("Each building chooses one theme. An anchor used by another theme stays empty if its own theme omits it.")]
        [SerializeField] private TownDecorationTheme[] buildingThemes = Array.Empty<TownDecorationTheme>();
        [Tooltip("One orientation entry per roadside prefab, shared by the road labels in this catalogue.")]
        [SerializeField] private TownRoadDecorationOrientation[] roadsidePrefabOrientations =
            Array.Empty<TownRoadDecorationOrientation>();

        internal TownRoadDecorationVariant[] CaptureRoadsideVariants(out TownRoadDecorationPrefab[] prefabs)
        {
            var variants = new List<TownRoadDecorationVariant>();
            var footprints = new List<TownRoadDecorationPrefab>();
            foreach (var binding in entries ?? Array.Empty<TownDecorationBinding>())
            {
                var kind = binding?.label switch { "town_road" => 0, "cart_track" => 1, _ => -1 };
                if (kind < 0 || binding.prefabs == null) continue;
                foreach (var prefab in binding.prefabs)
                {
                    if (prefab == null) continue;
                    var rotation = binding.RotationOffsetFor(prefab);
                    if (!TownRoadDecorationFootprint.TryCapture(prefab, rotation, out var size, out var groundOffset))
                    {
                        Debug.LogWarning($"Roadside prefab '{prefab.name}' needs measurable geometry or a valid Road Decoration Footprint.", prefab);
                        continue;
                    }
                    var orientation = RoadsideOrientationFor(prefab);
                    footprints.Add(new TownRoadDecorationPrefab {
                        index = variants.Count, kind = kind, half_length = size.y, half_width = size.x,
                        random_yaw = orientation?.randomizeRotationAroundUp ?? false,
                        align_to_normal = orientation?.alignUpToGroundNormal ?? false,
                    });
                    variants.Add(new TownRoadDecorationVariant(prefab, rotation, prefab.transform.localScale, groundOffset));
                }
            }
            prefabs = footprints.ToArray();
            return variants.ToArray();
        }

        private TownRoadDecorationOrientation RoadsideOrientationFor(GameObject prefab)
        {
            foreach (var entry in roadsidePrefabOrientations ?? Array.Empty<TownRoadDecorationOrientation>())
                if (entry != null && entry.prefab == prefab) return entry;
            return null;
        }

        internal TownDecorationTheme SelectBuildingTheme(uint rootSeed)
        {
            if (buildingThemes == null) return null;
            var count = 0;
            foreach (var theme in buildingThemes)
                if (theme?.bindings?.Length > 0) count++;
            if (count == 0) return null;

            var index = IslandRandom.Mix(rootSeed) % (uint)count;
            foreach (var theme in buildingThemes)
                if (theme?.bindings?.Length > 0 && index-- == 0) return theme;
            return null;
        }

        internal int CountPrefabs(string label) => CountPrefabs(label, null);

        private int CountPrefabs(string label, TownDecorationThemeBinding filter)
        {
            var count = 0;
            foreach (var entry in entries ?? Array.Empty<TownDecorationBinding>())
            {
                if (entry == null || entry.label != label || entry.prefabs == null) continue;
                foreach (var prefab in entry.prefabs)
                    if (prefab != null && (filter == null || filter.Includes(prefab))) count++;
            }
            return count;
        }

        internal (GameObject prefab, Quaternion rotationOffset) SelectPrefab(string label, uint variant) =>
            SelectPrefab(label, variant, null);

        internal (GameObject prefab, Quaternion rotationOffset) SelectPrefab(string label, uint variant, TownDecorationTheme theme)
        {
            var filter = theme?.FindBinding(label);
            if (theme != null && filter == null)
                foreach (var other in buildingThemes ?? Array.Empty<TownDecorationTheme>())
                    if (other?.FindBinding(label) != null) return default;

            var count = CountPrefabs(label, filter);
            if (count == 0) return default;

            var index = (int)(variant % (uint)count);
            foreach (var entry in entries)
            {
                if (entry == null || entry.label != label || entry.prefabs == null) continue;
                foreach (var prefab in entry.prefabs)
                    if (prefab != null && (filter == null || filter.Includes(prefab)) && index-- == 0)
                        return (prefab, entry.RotationOffsetFor(prefab));
            }
            return default;
        }
    }
}
