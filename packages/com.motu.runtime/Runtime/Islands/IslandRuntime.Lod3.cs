using System;
using Motu.Interop;
using Motu.Settings;
using Motu.Towns;
using Motu.World;
using UnityEngine;
using UnityEngine.Rendering;

namespace Motu.Islands
{
    public sealed partial class IslandRuntime
    {
        public const float DefaultLod3DistanceMetres = 1000f;
        public const float Lod3SubmergedDistanceMetres = 4000f;
        internal const float Lod3SubmersionRangeMetres = Lod3SubmergedDistanceMetres - DefaultLod3DistanceMetres;
        internal float Lod3DistanceMetres { get; set; } = DefaultLod3DistanceMetres;
        internal bool ConnectsToInlandTerrain { get; set; }
        private GameObject lod3Object;
        private Mesh lod3Mesh;
        private bool lod3Installed;
        private float lod3SinkDepth;
        private bool lod3CoastalStrip;
        private bool beyondLod3Distance;
        private bool lod3CoastSubmerged;
        internal TownRenderer Town { get; private set; }
        public bool IsLod3Visible => lod3Object != null && lod3Object.activeInHierarchy;
        public int Lod3TriangleCount => lod3Mesh != null ? (int)lod3Mesh.GetIndexCount(0) / 3 : 0;

        internal void SetTownRenderer(TownRenderer town)
        {
            RequireInstalling();
            Town = town;
        }

        internal void InstallLod3(IslandPreparedMesh prepared, float sinkDepth,
            IslandTerrainShape terrainShape = IslandTerrainShape.Island)
        {
            RequireInstalling();
            lod3SinkDepth = sinkDepth;
            lod3CoastalStrip = terrainShape == IslandTerrainShape.CoastalStrip;
            if (prepared == null)
            {
                // Fully submerged cells have no horizon surface, but can still finish installation.
                lod3Installed = true;
                return;
            }
            var shader = Resources.Load<Shader>("IslandHorizon")
                ?? throw new InvalidOperationException("The island horizon shader is unavailable.");
            var material = new Material(shader) { name = "Island LOD3 Horizon" };
            OwnMaterial(material);
            lod3Mesh = IslandMeshInterop.CreateGeneratedMesh(prepared);
            lod3Mesh.name = "Island LOD3 (Unsliced)";
            lod3Object = new GameObject("Island LOD3 Horizon");
            lod3Object.transform.SetParent(transform, false);
            lod3Object.AddComponent<MeshFilter>().sharedMesh = lod3Mesh;
            var renderer = lod3Object.AddComponent<MeshRenderer>();
            renderer.sharedMaterial = material;
            renderer.shadowCastingMode = ShadowCastingMode.Off;
            renderer.receiveShadows = false;
            renderer.lightProbeUsage = LightProbeUsage.Off;
            renderer.reflectionProbeUsage = ReflectionProbeUsage.Off;
            renderer.motionVectorGenerationMode = MotionVectorGenerationMode.ForceNoMotion;
            lod3Object.SetActive(false);
            lod3Installed = true;
        }

        public void SetViewPosition(Vector3 worldPosition)
        {
            var distance = HorizonDistance(transform, worldPosition, lod3CoastalStrip);
            Navigation?.NoteViewerDistance(distance);
            TerrainStreamer?.SetWheatHorizonDistance(distance, Lod3DistanceMetres);
            var submersion = HorizonSubmersion(transform, worldPosition, ConnectsToInlandTerrain, distance, Lod3DistanceMetres);
            if (lod3Object != null)
            {
                // Move only the silhouette; residency and wave masks retain the true island centre.
                lod3Object.transform.position = transform.position
                    - Vector3.up * (lod3SinkDepth * submersion);
            }
            var distant = distance > Lod3DistanceMetres;
            var submerged = lod3CoastalStrip && submersion >= 1f;
            if (distant == beyondLod3Distance && submerged == lod3CoastSubmerged) return;
            beyondLod3Distance = distant;
            lod3CoastSubmerged = submerged;
            if (State == IslandRuntimeState.Active || State == IslandRuntimeState.Dormant)
                ApplyLodVisibility();
        }

        internal static float HorizonSinkDepth(IslandGenerationSettings generation) =>
            generation.TerrainShape == IslandTerrainShape.CoastalStrip
                ? generation.MaximumHeightMetres + generation.CoastalSeamRidgeHeightMetres + generation.WorldSizeMetres * .25f
                : generation.MaximumHeightMetres;

        internal static float HorizonDistance(Transform origin, Vector3 viewer, bool coastalStrip)
        {
            // Measure each section independently while keeping the full tile
            // detailed when the viewer is standing on its outer corners.
            return coastalStrip
                ? origin.TransformVector(OffsetOutsideCoastalSection(origin.InverseTransformPoint(viewer))).magnitude
                : Vector3.Distance(viewer, origin.position);
        }

        internal static Vector3 OffsetOutsideCoastalSection(Vector3 relative)
        {
            var halfSize = IslandWorldManager.IslandSizeMetres * .5f;
            return new Vector3(relative.x - Mathf.Clamp(relative.x, -halfSize, halfSize), 0f,
                relative.z - Mathf.Clamp(relative.z, -halfSize, halfSize));
        }

        internal static float Lod3Submersion(float distance, float switchDistance) => Mathf.SmoothStep(0f, 1f,
            Mathf.InverseLerp(switchDistance,
                switchDistance + Lod3SubmersionRangeMetres, distance));

        internal static float HorizonSubmersion(Transform origin, Vector3 viewer,
            bool connectsToInlandTerrain, float distance, float switchDistance) => connectsToInlandTerrain
                ? CoastalHorizonSubmersion(distance, origin.InverseTransformPoint(viewer).z, switchDistance)
                : Lod3Submersion(distance, switchDistance);

        internal static float CoastalHorizonSubmersion(float distance, float inlandDistance, float switchDistance)
        {
            // Keep the inland ridge at its true height from the desert side.
            // Restore it across the back half of the coast before reaching the seam.
            var offshoreWeight = 1f - Mathf.SmoothStep(0f, 1f,
                Mathf.InverseLerp(0f, IslandWorldManager.IslandSizeMetres * .5f, inlandDistance));
            return Lod3Submersion(distance, switchDistance) * offshoreWeight;
        }

        private void ApplyLodVisibility()
        {
            TerrainStreamer?.RefreshPinnedColliders();
            RefreshNavigationRegistration();
            var far = beyondLod3Distance || State == IslandRuntimeState.Dormant;
            // Cancel pending tile transitions before deactivating their coroutine owner.
            if (far && TerrainStreamer != null && TerrainStreamer.gameObject.activeSelf)
                TerrainStreamer.ClearPlayerFocus();
            TerrainStreamer?.gameObject.SetActive(!far);
            Caves?.gameObject.SetActive(!far);
            if (lod3CoastalStrip) Town?.gameObject.SetActive(!far);
            else Town?.SetRoadVisibility(!far);
            lod3Object?.SetActive(far && !lod3CoastSubmerged);
        }

        private void ReleaseLod3()
        {
            lod3Installed = false;
            DestroyUnityObject(lod3Mesh);
            lod3Mesh = null;
            DestroyUnityObject(lod3Object);
            lod3Object = null;
        }
    }
}
