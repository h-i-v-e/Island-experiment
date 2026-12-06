using System;
using System.Collections.Generic;
using System.Linq;
using System.Reflection;
using System.Runtime.InteropServices;
using Motu.Interop;
using Motu.Islands;
using Motu.Settings;
using Motu.Streaming;
using Motu.World;
using NUnit.Framework;
using UnityEngine;
using Object = UnityEngine.Object;

namespace Motu.Tests
{
    public sealed class DesertTerrainNativeIntegrationTests
    {
        private const float Size = 2000f;
        private const int Segments = 128;
        private const float Spacing = Size / Segments;
        private const float PositionTolerance = .003f;
        private const float NormalTolerance = .0002f;

        [Test, Category("NativeIntegration"), Timeout(300000)]
        public void RotatedSouthernCoastJoinsDesertAcrossItsSplitRenderLodsAndTheClosingPeriod()
        {
            var host = new GameObject("Desert seam integration");
            var coast = IntPtr.Zero;
            try
            {
                var factory = host.AddComponent<CoherentIslandFactory>();
                ConfigureFactory(factory);
                var coastCell = new Vector2Int(1, factory.BottomCoastRow);
                var desertCell = coastCell + Vector2Int.down;
                var request = factory.CreateIslandGenerationRequest(coastCell);
                var rotation = request.WorldRotation;
                Assert.That(rotation * Vector3.forward, Is.EqualTo(Vector3.back));
                var coastCentre = IslandWorldManager.CellCentre(coastCell);
                var desertCentre = IslandWorldManager.CellCentre(desertCell);
                var desert = Prepare(factory, desertCell, out var desertSection);
                var seam = (coastCentre.z + desertCentre.z) * .5f;
                var expected = Boundary(new[] { desert }, desertCentre, desertSection.WorldRotation, true, seam, true);

                AssertDry(desert);
                var worldJoin = new Vector3(coastCentre.x + 150f, 0f, seam);
                var coastField = (Vector3)IslandGenerator.TerrainFieldOffset(request.Descriptor,
                    request.Generation.TerrainShape, request.CoastalInlandSouth)
                    + Quaternion.Inverse(rotation) * (worldJoin - coastCentre);
                var desertField = (Vector3)desertSection.FieldOffset
                    + Quaternion.Inverse(desertSection.WorldRotation) * (worldJoin - desertCentre);
                Assert.That(desertField, Is.EqualTo(coastField));
                Assert.That(expected.Max(point => point.position.y) - expected.Min(point => point.position.y),
                    Is.GreaterThan(1f), "The join must keep its relief.");
                coast = GenerateCoast(request);

                var area = new MotuNative.ExportArea(0, 0, 1, 1);
                for (var lod = 0; lod <= 2; lod++)
                {
                    // LOD0 exercises the Unity material export. Use the native render grid for
                    // the simplified geometry so this regression does not need to bake UV atlases.
                    var grid = lod == 0
                        ? TerrainGridWorker.Prepare(coast, area, lod, 2, 15, Size, default)
                        : CopyClampedGrid(coast, area, lod);
                    var actual = Boundary(grid, coastCentre, rotation, true, seam, lod == 0, $"Coast LOD{lod}");
                    AssertMatching(actual, expected, $"Coast LOD{lod}/desert", compareNormal: true);
                    if (lod == 0) AssertSoilTransition(grid);
                }

                MotuNative.CreateIslandLod3Mesh(coast, out var horizon);
                try
                {
                    Assert.That(horizon.handle, Is.Not.EqualTo(IntPtr.Zero));
                    var mesh = IslandMeshInterop.CopyGeneratedMeshData(horizon, Size);
                    var edge = Boundary(new[] { mesh }, coastCentre, rotation, true, seam, false, "Coast horizon");
                    AssertMatching(edge, expected, "Coast horizon/desert", compareNormal: false);
                }
                finally { MotuNative.ReleaseMesh(ref horizon); }

                // Southern local X is reversed. World cells 0 and 1 are across the
                // native seam between sections zero and two in a three-section period.
                var neighbourCell = desertCell + Vector2Int.left;
                var neighbourCentre = IslandWorldManager.CellCentre(neighbourCell);
                var neighbour = Prepare(factory, neighbourCell, out var neighbourSection);
                var closingX = (desertCentre.x + neighbourCentre.x) * .5f;
                AssertMatching(
                    Boundary(new[] { neighbour }, neighbourCentre, neighbourSection.WorldRotation, false, closingX, true),
                    Boundary(new[] { desert }, desertCentre, desertSection.WorldRotation, false, closingX, true),
                    "South closing period", compareNormal: true);

                var deeperCell = desertCell + Vector2Int.down;
                var deeperCentre = IslandWorldManager.CellCentre(deeperCell);
                var deeper = Prepare(factory, deeperCell, out var deeperSection);
                var rowSeam = (desertCentre.z + deeperCentre.z) * .5f;
                AssertDry(deeper);
                AssertMatching(
                    Boundary(new[] { desert }, desertCentre, desertSection.WorldRotation, true, rowSeam, true),
                    Boundary(new[] { deeper }, deeperCentre, deeperSection.WorldRotation, true, rowSeam, true),
                    "Consecutive inland rows", compareNormal: true);
            }
            finally
            {
                if (coast != IntPtr.Zero) MotuNative.ReleaseMotu(coast);
                Object.DestroyImmediate(host);
            }
        }

        internal static void ConfigureFactory(CoherentIslandFactory factory)
        {
            factory.TerrainGeneration.CoastalSectionCount = 3;
            factory.TerrainGeneration.CoastalSeamSegments = 16;
            factory.TerrainGeneration.InitialSoilDepthMetres = 5f;
            factory.TerrainGeneration.UseSnapshotCache = false;
            factory.CaveSettings.Enabled = false;
            factory.TownSettings.enabled = false;
            const BindingFlags fields = BindingFlags.Instance | BindingFlags.NonPublic;
            var type = typeof(CoherentIslandFactory);
            type.GetField("islandThreshold", fields).SetValue(factory, 1f);
            type.GetField("riverSettings", fields).SetValue(factory, new IslandRiverSettings());
            type.GetField("reedSettings", fields).SetValue(factory, new IslandReedSettings());
            type.GetField("fernSettings", fields).SetValue(factory, new IslandFernSettings());
            type.GetField("renderingSettings", fields).SetValue(factory, new IslandRenderingSettings());
        }

        private static IntPtr GenerateCoast(IslandGenerationRequest request)
        {
            var forest = request.ForestOptions;
            forest.noiseThreshold = 1f;
            forest.prototypeCount = 1;
            var hybrid = request.HybridForestOptions;
            hybrid.variantsPerSpecies = 1;
            var reeds = request.ReedOptions;
            reeds.coverageThreshold = 1f;
            var ferns = request.FernOptions;
            ferns.coverageThreshold = 1f;
            var handle = IslandPreparationPipeline.LoadOrGenerateNative(request.RandomSeed, request.Options,
                forest, reeds, ferns, null, 0, request.CaveOptions, request.CaveNetworkOptions,
                request.CaveWalkOptions, out _, hybrid, request.CoastalStripOptions);
            Assert.That(handle, Is.Not.EqualTo(IntPtr.Zero),
                Marshal.PtrToStringUTF8(CaveNative.GetLastCaveGenerationError()));
            return handle;
        }

        private static IslandPreparedMesh[] CopyClampedGrid(IntPtr coast, MotuNative.ExportArea area, int lod)
        {
            MotuNative.CreateMeshGrid(coast, ref area, lod, 2, 15, out var grid);
            try
            {
                Assert.That(grid.handle, Is.Not.EqualTo(IntPtr.Zero));
                Assert.That(grid.length, Is.EqualTo(4));
                var result = new IslandPreparedMesh[grid.length];
                var stride = Marshal.SizeOf<MotuNative.ExportMesh>();
                for (var i = 0; i < result.Length; i++)
                {
                    var tile = Marshal.PtrToStructure<MotuNative.ExportMesh>(IntPtr.Add(grid.data, i * stride));
                    if (tile.triangles.length != 0)
                        result[i] = IslandMeshInterop.CopyTerrainMeshData(tile, lod, Size);
                }
                return result;
            }
            finally { MotuNative.ReleaseMeshGrid(ref grid); }
        }

        private static IslandPreparedMesh Prepare(CoherentIslandFactory factory, Vector2Int cell,
            out DesertSectionRequest section)
        {
            Assert.That(factory.TryCreateDesertSection(cell.x, cell.y, out section), Is.True);
            return DesertTerrainTile.Prepare(section.Seed, section.SectionIndex, section.SectionCount,
                section.InlandRow, Size, section.MaximumHeightMetres);
        }

        private static (Vector3 position, Vector3 normal)[] Boundary(IEnumerable<IslandPreparedMesh> meshes,
            Vector3 centre, Quaternion rotation, bool alongX, float seam, bool expectDry,
            string description = "Desert")
        {
            var points = new (Vector3 position, Vector3 normal)[Segments + 1];
            var seen = new bool[Segments + 1];
            var segments = new bool[Segments];
            var start = (alongX ? centre.x : centre.z) - Size * .5f;
            foreach (var mesh in meshes)
            {
                if (mesh == null) continue;
                var sampleIndices = new int[mesh.vertices.Length];
                Array.Fill(sampleIndices, -1);
                for (var index = 0; index < mesh.vertices.Length; index++)
                {
                    var point = centre + rotation * mesh.vertices[index];
                    var perpendicular = alongX ? point.z : point.x;
                    if (Mathf.Abs(perpendicular - seam) > PositionTolerance) continue;
                    var along = alongX ? point.x : point.z;
                    var sample = Mathf.RoundToInt((along - start) / Spacing);
                    Assert.That(sample, Is.InRange(0, Segments));
                    Assert.That(along, Is.EqualTo(start + sample * Spacing).Within(PositionTolerance));
                    var normal = mesh.normals.Length == 0 ? default : rotation * mesh.normals[index];
                    if (seen[sample])
                    {
                        Assert.That(Vector3.Distance(point, points[sample].position), Is.LessThan(PositionTolerance));
                        Assert.That(Vector3.Distance(normal, points[sample].normal), Is.LessThan(NormalTolerance));
                    }
                    if (expectDry)
                    {
                        Assert.That(1f - mesh.soilDeficit[index], Is.Zero, $"Soil at seam sample {sample}");
                        Assert.That(mesh.material[index].g, Is.Zero, $"Grass at seam sample {sample}");
                    }
                    points[sample] = (point, normal);
                    seen[sample] = true;
                    sampleIndices[index] = sample;
                }
                for (var triangle = 0; triangle < mesh.triangles.Length; triangle += 3)
                for (var side = 0; side < 3; side++)
                {
                    var a = sampleIndices[mesh.triangles[triangle + side]];
                    var b = sampleIndices[mesh.triangles[triangle + (side + 1) % 3]];
                    if (a < 0 || b < 0 || a == b) continue;
                    Assert.That(Math.Abs(b - a), Is.EqualTo(1), "Join triangles must use adjacent seam vertices.");
                    segments[Math.Min(a, b)] = true;
                }
            }
            var missingSamples = Enumerable.Range(0, seen.Length).Where(sample => !seen[sample]);
            var missingSegments = Enumerable.Range(0, segments.Length).Where(segment => !segments[segment]);
            Assert.That(missingSamples, Is.Empty, description + " missing lattice samples");
            Assert.That(missingSegments, Is.Empty, description + " missing boundary segments");
            return points;
        }

        private static void AssertMatching((Vector3 position, Vector3 normal)[] a,
            (Vector3 position, Vector3 normal)[] b, string seam, bool compareNormal)
        {
            for (var i = 0; i < a.Length; i++)
            {
                Assert.That(Vector3.Distance(a[i].position, b[i].position), Is.LessThan(PositionTolerance),
                    $"{seam} position at sample {i}");
                if (compareNormal)
                    Assert.That(Vector3.Distance(a[i].normal, b[i].normal), Is.LessThan(NormalTolerance),
                        $"{seam} normal at sample {i}");
            }
        }

        private static void AssertDry(IslandPreparedMesh mesh)
        {
            Assert.That(mesh.soilDeficit, Has.Length.EqualTo(mesh.vertices.Length));
            Assert.That(mesh.soilDeficit, Is.All.EqualTo(1f));
            Assert.That(mesh.material.All(material => material.g == 0f), Is.True);
            Assert.That(mesh.vertices.Length, Is.LessThanOrEqualTo((Segments + 1) * (Segments + 1)));
        }

        private static void AssertSoilTransition(IEnumerable<IslandPreparedMesh> meshes)
        {
            var transitionSoil = new List<float>();
            var fartherSoil = new List<float>();
            foreach (var mesh in meshes)
            {
                if (mesh == null) continue;
                for (var i = 0; i < mesh.vertices.Length; i++)
                {
                    var distanceToRear = Size * .5f - mesh.vertices[i].z;
                    var soil = 1f - mesh.soilDeficit[i];
                    if (distanceToRear > 30f && distanceToRear < 100f) transitionSoil.Add(soil);
                    if (distanceToRear > 200f && distanceToRear < 300f) fartherSoil.Add(soil);
                }
            }
            Assert.That(transitionSoil, Is.Not.Empty);
            Assert.That(fartherSoil, Is.Not.Empty);
            Assert.That(transitionSoil.Max(), Is.GreaterThan(0f));
            Assert.That(transitionSoil.Max() - transitionSoil.Min(), Is.GreaterThan(.005f));
            Assert.That(transitionSoil.Average(), Is.LessThan(fartherSoil.Average()));
        }
    }
}
