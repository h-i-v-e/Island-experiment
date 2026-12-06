using System;
using System.Runtime.InteropServices;
using UnityEngine;
using UnityEngine.Rendering;
using Motu.Islands;

namespace Motu.Interop
{
    internal static class IslandMeshInterop
    {
        internal static bool IsFinite(float value) =>
            !float.IsNaN(value) && !float.IsInfinity(value);

        internal static bool IsFinite(Vector3 value) =>
            IsFinite(value.x) && IsFinite(value.y) && IsFinite(value.z);

        internal static IslandPreparedMesh CopyTerrainMeshData(
            MotuNative.ExportMesh source,
            int lod,
            float worldSize,
            IntPtr terrain = default)
        {
            return CopyTerrainMeshData(source, lod, worldSize, GetTerrainCoverageSources(terrain));
        }

        internal static (IntPtr roads, IntPtr gravel, IntPtr dirt) GetTerrainCoverageSources(IntPtr terrain)
        {
            if (terrain == IntPtr.Zero)
                return default;
            var roads = MotuNative.HasTerrainRoadCoverage(terrain) != 0 ? terrain : IntPtr.Zero;
            var gravel = roads != IntPtr.Zero || MotuNative.HasTerrainCartTracks(terrain) != 0
                ? terrain : IntPtr.Zero;
            var dirt = MotuNative.HasTerrainDirtCoverage(terrain) != 0 ? terrain : IntPtr.Zero;
            return (roads, gravel, dirt);
        }

        internal static IslandPreparedMesh CopyTerrainMeshData(
            MotuNative.ExportMesh source,
            int lod,
            float worldSize,
            (IntPtr roads, IntPtr gravel, IntPtr dirt) coverageSources,
            bool readSoilDeficit = false)
        {
            float[] roadCoverage = null;
            if (coverageSources.roads != IntPtr.Zero && source.vertices.length > 0)
            {
                var weights = new float[source.vertices.length];
                if (MotuNative.CopyTerrainRoadCoverage(coverageSources.roads, source.vertices, weights) != 1)
                    throw new InvalidOperationException("The Rust terrain export could not mark road vertices.");
                if (Array.Exists(weights, weight => weight > 0f))
                    roadCoverage = weights;
            }

            float[] gravelCoverage = null;
            if (coverageSources.gravel != IntPtr.Zero && source.vertices.length > 0)
            {
                var weights = new float[source.vertices.length];
                if (MotuNative.CopyTerrainGravelCoverage(coverageSources.gravel, source.vertices, weights) != 1)
                    throw new InvalidOperationException("The Rust terrain export could not mark gravel vertices.");
                if (Array.Exists(weights, weight => weight > 0f))
                    gravelCoverage = weights;
            }

            var data = CopyMeshData(
                source.vertices,
                source.normals,
                source.triangles,
                source.uv,
                source.material,
                source.environment,
                true,
                true,
                worldSize,
                roadCoverage,
                gravelCoverage,
                readSoilDeficit);

            float[] dirtCoverage = null;
            if (coverageSources.dirt != IntPtr.Zero)
            {
                dirtCoverage = new float[source.vertices.length];
                if (MotuNative.CopyTerrainDirtCoverage(coverageSources.dirt, source.vertices, dirtCoverage) != 1)
                    throw new InvalidOperationException("The Rust terrain export could not mark dirt vertices.");
            }
            // Terrain COLOR packs intentional dirt, grass, river bed and coastal sand.
            // Stone follows the rendered mesh normals in the shader.
            for (var index = 0; index < data.material.Length; index++)
                data.material[index].r = dirtCoverage?[index] ?? 0f;
            return data;
        }

        internal static Mesh CopyTerrainMesh(
            MotuNative.ExportMesh source,
            int lod,
            float worldSize)
        {
            return CreateTerrainMesh(CopyTerrainMeshData(source, lod, worldSize), lod);
        }

        internal static Mesh CreateTerrainMesh(IslandPreparedMesh source, int lod)
        {
            return CreateMesh(source, false, terrainEnvironment: true);
        }

        internal static IslandPreparedMesh CopyRiverMeshData(
            MotuNative.ExportMesh source,
            float worldSize)
        {
            return CopyMeshData(
                source.vertices,
                source.normals,
                source.triangles,
                source.uv,
                source.material,
                source.environment,
                false,
                false,
                worldSize);
        }

        internal static Mesh CreateRiverMesh(IslandPreparedMesh source)
        {
            return CreateMesh(source, false);
        }

        internal static IslandPreparedMesh CopyGeneratedMeshData(
            MotuNative.ExportMesh source,
            float worldSize)
        {
            return CopyMeshData(
                source.vertices,
                source.normals,
                source.triangles,
                source.uv,
                source.material,
                source.environment,
                false,
                false,
                worldSize);
        }

        internal static IslandPreparedMesh CopyOptionalGeneratedMeshData(MotuNative.ExportMesh source, float worldSize)
        {
            // A valid export may contain no surface above the terrain render floor.
            if (source.vertices.length == 0 && source.triangles.length == 0)
                return null;
            return CopyGeneratedMeshData(source, worldSize);
        }

        internal static IslandPreparedMesh CopyNavigationMeshData(MotuNative.ExportMesh source, float worldSize)
        {
            if (source.vertices.length == 0 && source.triangles.length == 0) return null;
            if (source.vertices.data == IntPtr.Zero || source.triangles.data == IntPtr.Zero
                || source.triangles.length <= 0 || source.triangles.length % 3 != 0)
                throw new InvalidOperationException("Invalid native navigation mesh.");
            var vertices = CopyVector3Array(source.vertices, true, worldSize);
            var indices = new int[source.triangles.length];
            Marshal.Copy(source.triangles.data, indices, 0, indices.Length);
            for (var i = 0; i < indices.Length; i += 3)
            {
                for (var corner = 0; corner < 3; corner++)
                    if (indices[i + corner] < 0 || indices[i + corner] >= vertices.Length)
                        throw new InvalidOperationException("Invalid native navigation triangle index.");
                (indices[i + 1], indices[i + 2]) = (indices[i + 2], indices[i + 1]);
            }
            // Navigation needs geometry and the river mask, not render normals,
            // texture UVs, or environment sidecars for this full-island copy.
            return new IslandPreparedMesh(vertices, Array.Empty<Vector3>(), indices,
                Array.Empty<Vector2>(), CopyMaterialArray(source.material), Array.Empty<Vector2>());
        }

        internal static Mesh CreateGeneratedMesh(IslandPreparedMesh source)
        {
            return CreateMesh(source, false);
        }

        private static IslandPreparedMesh CopyMeshData(
            MotuNative.Vector3Array sourceVertices,
            MotuNative.Vector3Array sourceNormals,
            MotuNative.TriangleArray sourceTriangles,
            MotuNative.Vector2Array sourceUv,
            MotuNative.Vector4Array sourceMaterial,
            MotuNative.Vector2Array sourceEnvironment,
            bool requireMaterial,
            bool createSurfaceMapCoordinates,
            float worldSize,
            float[] roadCoverage = null,
            float[] gravelCoverage = null,
            bool readSoilDeficit = false)
        {
            if (sourceVertices.data == IntPtr.Zero || sourceVertices.length == 0)
            {
                throw new InvalidOperationException("The Rust generator returned an empty mesh.");
            }

            var vertices = CopyVector3Array(sourceVertices, true, worldSize);
            var normals = CopyVector3Array(sourceNormals, false, worldSize);
            var triangles = new int[sourceTriangles.length];
            Marshal.Copy(sourceTriangles.data, triangles, 0, triangles.Length);

            // Rust is Z-up while Unity is Y-up. Swapping axes reflects the coordinate
            // system, so reverse each triangle to retain the original front face.
            for (var index = 0; index + 2 < triangles.Length; index += 3)
            {
                (triangles[index + 1], triangles[index + 2]) =
                    (triangles[index + 2], triangles[index + 1]);
            }

            Vector2[] uv;
            if (sourceUv.data != IntPtr.Zero && sourceUv.length == vertices.Length)
            {
                uv = CopyVector2Array(sourceUv);
            }
            else if (createSurfaceMapCoordinates)
            {
                uv = CreateTerrainUv(vertices, worldSize);
            }
            else
            {
                uv = Array.Empty<Vector2>();
            }

            var material = CopyMaterialArray(sourceMaterial);
            if (requireMaterial && material.Length != vertices.Length)
            {
                throw new InvalidOperationException(
                    "The Rust terrain export returned invalid material attributes.");
            }

            var environment = sourceEnvironment.data != IntPtr.Zero
                && sourceEnvironment.length == vertices.Length
                    ? CopyVector2Array(sourceEnvironment)
                    : Array.Empty<Vector2>();
            if (requireMaterial && environment.Length != vertices.Length)
            {
                throw new InvalidOperationException(
                    "The Rust terrain export returned invalid environment attributes.");
            }

            float[] soilDeficit = null;
            if (readSoilDeficit)
            {
                // Atlas export red carries soil deficit. Unity terrain colour red
                // is subsequently replaced with intentional dirt paint.
                soilDeficit = new float[material.Length];
                for (var index = 0; index < material.Length; index++)
                    soilDeficit[index] = material[index].r;
            }

            return new IslandPreparedMesh(vertices, normals, triangles, uv, material, environment,
                roadCoverage: roadCoverage, gravelCoverage: gravelCoverage, soilDeficit: soilDeficit);
        }

        private static Mesh CreateMesh(IslandPreparedMesh source, bool createTangents, bool terrainEnvironment = false)
        {
            var mesh = new Mesh
            {
                name = "Motu Generated Mesh",
                indexFormat = source.vertices.Length > ushort.MaxValue
                    ? IndexFormat.UInt32
                    : IndexFormat.UInt16,
                vertices = source.vertices,
                normals = source.normals,
                triangles = source.triangles,
            };

            if (source.uv.Length == source.vertices.Length)
            {
                if (source.soilDeficit.Length == source.vertices.Length)
                {
                    var atlasUv = new Vector3[source.uv.Length];
                    for (var index = 0; index < atlasUv.Length; index++)
                        atlasUv[index] = new Vector3(source.uv[index].x, source.uv[index].y,
                            source.soilDeficit[index]);
                    mesh.SetUVs(0, atlasUv);
                }
                else
                {
                    mesh.uv = source.uv;
                }
            }
            if (source.material.Length == source.vertices.Length)
            {
                mesh.colors = source.material;
            }
            if (source.environment.Length == source.vertices.Length)
            {
                // UV1 carries terrain environment weights or vegetation-specific data
                // (fallen wood uses it for end-grain texture coordinates).
                if (terrainEnvironment)
                {
                    // Keep the UV layout consistent when streaming combines tiles into a batch.
                    bool hasRoads = source.roadCoverage.Length == source.vertices.Length;
                    bool hasGravel = source.gravelCoverage.Length == source.vertices.Length;
                    var environment = new Vector4[source.vertices.Length];
                    for (var index = 0; index < environment.Length; index++)
                    {
                        var weights = source.environment[index];
                        // Missing UV components default to W=1 on older terrain meshes.
                        environment[index] = new Vector4(
                            weights.x, weights.y,
                            hasRoads ? source.roadCoverage[index] : 0f,
                            hasGravel ? 1f - source.gravelCoverage[index] : 1f);
                    }
                    mesh.SetUVs(1, environment);
                }
                else
                {
                    mesh.uv2 = source.environment;
                }
            }
            if (source.caveAttributes.Length == source.vertices.Length)
                mesh.SetUVs(2, source.caveAttributes);
            if (createTangents)
            {
                mesh.RecalculateTangents();
            }

            mesh.RecalculateBounds();
            mesh.UploadMeshData(false);
            return mesh;
        }

        private static Vector2[] CreateTerrainUv(Vector3[] vertices, float worldSize)
        {
            var uv = new Vector2[vertices.Length];
            for (var index = 0; index < vertices.Length; index++)
            {
                uv[index] = new Vector2(
                    vertices[index].x / worldSize + 0.5f,
                    vertices[index].z / worldSize + 0.5f);
            }
            return uv;
        }

        private static Vector3[] CopyVector3Array(
            MotuNative.Vector3Array source,
            bool position,
            float worldSize)
        {
            if (source.data == IntPtr.Zero || source.length == 0)
            {
                return Array.Empty<Vector3>();
            }

            var packed = new float[checked(source.length * 3)];
            Marshal.Copy(source.data, packed, 0, packed.Length);
            var result = new Vector3[source.length];
            for (var index = 0; index < result.Length; index++)
            {
                var offset = index * 3;
                var x = packed[offset];
                var y = packed[offset + 1];
                var z = packed[offset + 2];
                if (!IsFinite(x) || !IsFinite(y) || !IsFinite(z))
                {
                    throw new InvalidOperationException(
                        $"The Rust generator returned a non-finite "
                        + $"{(position ? "position" : "normal")} at index {index}.");
                }
                result[index] = position
                    ? new Vector3(
                        (x - 0.5f) * worldSize,
                        z * worldSize,
                        (y - 0.5f) * worldSize)
                    : new Vector3(x, z, y).normalized;
            }

            return result;
        }

        internal static Vector2[] CopyVector2Array(MotuNative.Vector2Array source)
        {
            var packed = new float[checked(source.length * 2)];
            Marshal.Copy(source.data, packed, 0, packed.Length);
            var result = new Vector2[source.length];
            for (var index = 0; index < result.Length; index++)
            {
                result[index] = new Vector2(packed[index * 2], packed[index * 2 + 1]);
            }

            return result;
        }

        private static Color[] CopyMaterialArray(MotuNative.Vector4Array source)
        {
            if (source.data == IntPtr.Zero || source.length == 0)
            {
                return Array.Empty<Color>();
            }

            var packed = new float[checked(source.length * 4)];
            Marshal.Copy(source.data, packed, 0, packed.Length);
            var result = new Color[source.length];
            for (var index = 0; index < result.Length; index++)
            {
                var offset = index * 4;
                result[index] = new Color(
                    packed[offset],
                    packed[offset + 1],
                    packed[offset + 2],
                    packed[offset + 3]);
            }
            return result;
        }

    }
}
