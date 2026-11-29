using System;
using System.Collections.Generic;
using UnityEngine;
using static Motu.Rendering.UnityObjectLifetime;

namespace Motu.Towns
{
    [ExecuteAlways, DisallowMultipleComponent]
    public sealed class BuildingDecorationPreview : MonoBehaviour
    {
        [SerializeField] private TextAsset buildingRecipe;
        [SerializeField] private TownDecorationCatalogue decorationCatalogue;
        [SerializeField, Tooltip("Optional material bindings for recipes that reference external material JSON files.")]
        private TownRecipeCatalogue materialCatalogue;
        [SerializeField, Tooltip("The runtime building identity used to select the theme and seed each anchor's decoration.")]
        private uint buildingSeed = 42;

        private TownRenderer owner;
        private GameObject building;
        private GameObject props;

        internal TextAsset Recipe { get => buildingRecipe; set => buildingRecipe = value; }
        internal TownDecorationCatalogue Catalogue { get => decorationCatalogue; set => decorationCatalogue = value; }
        internal TownRecipeCatalogue MaterialCatalogue { get => materialCatalogue; set => materialCatalogue = value; }
        internal bool HasBuilding => building != null;
        internal IReadOnlyList<TownDecorationAnchor> Anchors =>
            building != null && building.TryGetComponent<TownDecorationAnchors>(out var mounts)
                ? mounts.Anchors : Array.Empty<TownDecorationAnchor>();

        internal void SetBuilding(TownPrototype prototype)
        {
            var next = TownRenderer.BuildDecorationPreview(transform, prototype);
            Clear();
            (owner, building) = next;
        }

        internal int ShowDecorations(int selected, uint? variant, GameObject trialPrefab, Quaternion? trialAxes)
        {
            if (props != null) DestroyUnityObject(props);
            props = null;
            var anchors = Anchors;
            var theme = decorationCatalogue != null ? decorationCatalogue.SelectBuildingTheme(buildingSeed) : null;
            int mounted = 0;
            for (var index = 0; index < anchors.Count; index++)
            {
                var anchor = anchors[index];
                var anchorSeed = TownDecorationAnchors.AnchorSeed(buildingSeed, anchor.Id);
                var (prefab, rotation) = SelectDecoration(anchor.Label, theme, anchorSeed,
                    index == selected ? variant : null, index == selected ? trialPrefab : null);
                if (prefab == null) continue;
                if (props == null)
                {
                    props = new GameObject("Decoration previews") { hideFlags = HideFlags.HideAndDontSave };
                    props.SetActive(false);
                    props.transform.SetParent(building.transform, false);
                }
                var instance = Instantiate(prefab, props.transform, false);
                anchor.Mount(instance.transform, props.transform, prefab.transform.localScale,
                    index == selected ? trialAxes ?? rotation : rotation);
                TownDecorationTree.Apply(instance.transform, unchecked((int)buildingSeed), unchecked((int)anchorSeed));
                foreach (var child in instance.GetComponentsInChildren<Transform>(true))
                    child.gameObject.hideFlags = HideFlags.DontSave;
                instance.SetActive(true);
                mounted++;
            }
            if (props != null) props.SetActive(true);
            return mounted;
        }

        private (GameObject, Quaternion) SelectDecoration(string label, TownDecorationTheme theme,
            uint anchorSeed, uint? variant, GameObject trialPrefab)
        {
            if (trialPrefab != null) return (trialPrefab, Quaternion.identity);
            if (decorationCatalogue == null) return default;
            return variant.HasValue
                ? decorationCatalogue.SelectPrefab(label, variant.Value)
                : decorationCatalogue.SelectPrefab(label, anchorSeed, theme);
        }

        internal Bounds BuildingBounds()
        {
            var bounds = new Bounds(transform.position, Vector3.one);
            if (building == null) return bounds;
            var renderers = building.GetComponent<LODGroup>().GetLODs()[0].renderers;
            if (renderers.Length == 0) return bounds;
            bounds = renderers[0].bounds;
            for (var index = 1; index < renderers.Length; index++) bounds.Encapsulate(renderers[index].bounds);
            return bounds;
        }

        internal bool TryGetWalkthroughSpawn(out Pose spawn)
        {
            var centre = BuildingBounds().center;
            foreach (var door in building.GetComponentsInChildren<TownDoor>())
            {
                if (!door.IsExterior || !door.TryGetComponent<BoxCollider>(out var leaf)) continue;
                var threshold = door.transform.TransformPoint(leaf.center);
                threshold.y = door.transform.position.y;
                var outward = door.transform.forward;
                if (Vector3.Dot(outward, threshold - centre) < 0f) outward = -outward;
                spawn = new Pose(threshold + outward * 1.7f + Vector3.up * .06f, Quaternion.LookRotation(-outward));
                return true;
            }
            spawn = default;
            return false;
        }

        internal Pose AnchorPose(int index)
        {
            var anchor = Anchors[index];
            var root = building.transform;
            return new Pose(root.TransformPoint(anchor.LocalPosition), root.rotation * anchor.LocalRotation);
        }

        internal void Clear()
        {
            if (owner != null) owner.DestroyDecorationPreview();
            owner = null;
            building = null;
            props = null;
        }

        private void OnDisable() => Clear();
    }
}
