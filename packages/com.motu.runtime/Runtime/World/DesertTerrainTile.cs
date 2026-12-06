using System;
using Motu.Interop;
using Motu.Islands;
using UnityEngine;
using static Motu.Rendering.UnityObjectLifetime;

namespace Motu.World
{
    internal sealed partial class DesertTerrainTile : MonoBehaviour
    {
        internal const int Intervals = 128;
        private const int SamplesPerSide = Intervals + 1;

        private Mesh mesh;
        private MeshRenderer terrainRenderer;
        private MeshCollider terrainCollider;
        private MaterialPropertyBlock properties;
        private Matrix4x4 appliedWorldToLocal;
        private Vector3[] groundVertices;
        private float horizonOffset;
        private bool horizonVisible = true;

        internal bool HasActiveCollider => terrainCollider != null && terrainCollider.enabled
            && gameObject.activeInHierarchy && terrainCollider.sharedMesh == mesh;

        internal static IslandPreparedMesh Prepare(int seed, uint sectionIndex, uint sectionCount,
            long inlandRow, float worldSizeMetres, float maximumHeightMetres)
        {
            if (!float.IsFinite(worldSizeMetres) || worldSizeMetres <= 0f)
                throw new ArgumentOutOfRangeException(nameof(worldSizeMetres));
            var success = MotuNative.CreateDesertTerrainMesh(seed, sectionIndex, sectionCount,
                inlandRow, maximumHeightMetres, out var native);
            try
            {
                const int vertexCount = SamplesPerSide * SamplesPerSide;
                if (success != 1 || native.handle == IntPtr.Zero
                    || native.vertices.length != vertexCount || native.vertices.data == IntPtr.Zero
                    || native.normals.length != vertexCount || native.normals.data == IntPtr.Zero
                    || native.uv.length != vertexCount || native.uv.data == IntPtr.Zero
                    || native.triangles.length != Intervals * Intervals * 6
                    || native.triangles.data == IntPtr.Zero)
                    throw new InvalidOperationException("The native desert terrain export is invalid.");

                return IslandMeshInterop.CopyTerrainMeshData(native, 0, worldSizeMetres,
                    coverageSources: default, readSoilDeficit: true);
            }
            finally
            {
                MotuNative.ReleaseMesh(ref native);
            }
        }

        internal void Install(IslandPreparedMesh prepared, Material sharedMaterial,
            Vector4 fieldOffset, bool enableCollision = false)
        {
            if (prepared == null) throw new ArgumentNullException(nameof(prepared));
            if (sharedMaterial == null) throw new ArgumentNullException(nameof(sharedMaterial));
            if (mesh != null) throw new InvalidOperationException("The desert tile is already installed.");

            groundVertices = prepared.vertices;
            mesh = IslandMeshInterop.CreateTerrainMesh(prepared, 2);
            mesh.name = "Desert terrain mesh";
            var visual = new GameObject("Desert terrain renderer") { layer = gameObject.layer };
            visual.transform.SetParent(transform, false);
            visual.AddComponent<MeshFilter>().sharedMesh = mesh;
            terrainRenderer = visual.AddComponent<MeshRenderer>();
            terrainRenderer.sharedMaterial = sharedMaterial;
            properties = new MaterialPropertyBlock();
            properties.SetVector(RendererProperties.TerrainFieldOffset, fieldOffset);
            UpdateFieldTransform();
            SetCollisionEnabled(enableCollision);
        }

        internal void SetCollisionEnabled(bool enabled)
        {
            if (enabled)
            {
                if (mesh == null || HasActiveCollider) return;
                terrainCollider ??= gameObject.AddComponent<MeshCollider>();
                terrainCollider.sharedMesh = mesh;
                terrainCollider.enabled = true;
            }
            else if (terrainCollider != null)
            {
                terrainCollider.enabled = false;
                terrainCollider.sharedMesh = null;
            }
            ApplyHorizonState();
        }

        internal void SetHorizonOffset(float downwardMetres, bool visible)
        {
            if (horizonOffset == downwardMetres && horizonVisible == visible) return;
            horizonOffset = downwardMetres;
            horizonVisible = visible;
            ApplyHorizonState();
        }

        private void ApplyHorizonState()
        {
            if (terrainRenderer == null) return;
            var walkable = HasActiveCollider;
            terrainRenderer.enabled = walkable || horizonVisible;
            var offset = walkable ? Vector3.zero : Vector3.down * horizonOffset;
            if (terrainRenderer.transform.localPosition == offset) return;
            terrainRenderer.transform.localPosition = offset;
            UpdateFieldTransform();
        }

        internal bool TryGetGroundHeight(Vector3 worldPosition, out float height) =>
            TryGetGroundHeight(worldPosition, out height, out _);

        internal bool TryGetGroundHeight(Vector3 worldPosition, out float height, out Vector3 normal)
        {
            height = default;
            normal = Vector3.up;
            if (groundVertices == null || !IslandMeshInterop.IsFinite(worldPosition)) return false;

            var localPosition = transform.InverseTransformPoint(worldPosition);
            if (!TrySampleGround(groundVertices, localPosition, out var localHeight, out var localNormal))
                return false;

            localPosition.y = localHeight;
            height = transform.TransformPoint(localPosition).y;
            normal = transform.TransformDirection(localNormal);
            return true;
        }

        internal bool TryGetTerrainSurface(Vector3 worldPosition, out TerrainSurfaceSample sample)
        {
            sample = default;
            if (!TryGetGroundHeight(worldPosition, out var height, out var normal)) return false;

            // Match the dry-ground slope cutoffs in TerrainCoverageCommon.
            var kind = normal.y >= 0.9848078f ? TerrainSurfaceKind.Sand
                : normal.y >= 0.7071068f ? TerrainSurfaceKind.Dirt : TerrainSurfaceKind.Stone;
            sample = new TerrainSurfaceSample(kind, height, transform.position.y);
            return true;
        }

        internal static bool TrySampleGround(IslandPreparedMesh prepared, Vector3 localPosition,
            out float height, out Vector3 normal) =>
            TrySampleGround(prepared?.vertices, localPosition, out height, out normal);

        internal static bool TrySampleProceduralGround(int seed, uint sectionIndex, uint sectionCount,
            long inlandRow, float worldSizeMetres, float maximumHeightMetres, Vector3 localPosition,
            out float height)
        {
            height = default;
            if (!float.IsFinite(worldSizeMetres) || worldSizeMetres <= 0f
                || !IslandMeshInterop.IsFinite(localPosition)) return false;

            var x = localPosition.x / worldSizeMetres + .5f;
            var z = localPosition.z / worldSizeMetres + .5f;
            if (x < 0f || x > 1f || z < 0f || z > 1f) return false;

            var sample = MotuNative.SampleDesertTerrainHeight(seed, sectionIndex, sectionCount,
                inlandRow, maximumHeightMetres, x, z);
            if (!float.IsFinite(sample)) return false;
            height = sample * (worldSizeMetres / IslandWorldManager.IslandSizeMetres);
            return true;
        }

        private static bool TrySampleGround(Vector3[] vertices, Vector3 localPosition,
            out float height, out Vector3 normal)
        {
            height = default;
            normal = Vector3.up;
            if (vertices == null || vertices.Length != SamplesPerSide * SamplesPerSide
                || !IslandMeshInterop.IsFinite(localPosition)) return false;

            var halfSize = vertices[^1].x;
            if (!(halfSize > 0f)) return false;
            var spacing = halfSize * (2f / Intervals);
            var x = (localPosition.x + halfSize) / spacing;
            var z = (localPosition.z + halfSize) / spacing;
            if (x < 0f || x > Intervals || z < 0f || z > Intervals) return false;

            var column = Math.Min((int)x, Intervals - 1);
            var row = Math.Min((int)z, Intervals - 1);
            var cell = new GroundCell(vertices, column, row);
            cell.Sample(x - column, z - row, spacing, out height, out normal);
            return true;
        }

        private void LateUpdate()
        {
            if (terrainRenderer != null
                && appliedWorldToLocal != terrainRenderer.transform.worldToLocalMatrix)
                UpdateFieldTransform();
        }

        private void UpdateFieldTransform()
        {
            appliedWorldToLocal = terrainRenderer.transform.worldToLocalMatrix;
            properties.SetMatrix(RendererProperties.IslandWorldToLocal, appliedWorldToLocal);
            terrainRenderer.SetPropertyBlock(properties);
        }

        private void OnDestroy()
        {
            if (terrainCollider != null) terrainCollider.sharedMesh = null;
            DestroyUnityObject(mesh);
        }

        private static class RendererProperties
        {
            internal static readonly int TerrainFieldOffset = Shader.PropertyToID("_MotuTerrainFieldOffset");
            internal static readonly int IslandWorldToLocal = Shader.PropertyToID("_IslandWorldToLocal");
        }

        private readonly struct GroundCell
        {
            internal readonly float H00, H10, H01, H11;

            internal GroundCell(Vector3[] vertices, int x, int z)
            {
                var index = z * SamplesPerSide + x;
                H00 = vertices[index].y;
                H10 = vertices[index + 1].y;
                H01 = vertices[index + SamplesPerSide].y;
                H11 = vertices[index + SamplesPerSide + 1].y;
            }

            internal void Sample(float x, float z, float spacing, out float height, out Vector3 normal)
            {
                if (x + z <= 1f)
                {
                    height = H00 + x * (H10 - H00) + z * (H01 - H00);
                    normal = new Vector3(H00 - H10, spacing, H00 - H01).normalized;
                }
                else
                {
                    height = H11 + (1f - x) * (H01 - H11) + (1f - z) * (H10 - H11);
                    normal = new Vector3(H01 - H11, spacing, H10 - H11).normalized;
                }
            }
        }
    }
}
