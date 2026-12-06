using System;
using Motu.World;
using UnityEngine;

namespace Motu.Streaming
{
    public sealed partial class TerrainTileStreamer
    {
        /// <summary>Queries resident CPU terrain without activating colliders or changing streaming.</summary>
        public TerrainFootprintQueryStatus QueryTerrainFootprint(TerrainFootprint footprint,
            out TerrainFootprintSample sample, int maximumCellTests = 262144)
        {
            Span<FootprintPoint> corners = stackalloc FootprintPoint[4];
            var valid = TerrainFootprintGeometry.TryGetCornerOffsets(footprint, corners, out _, out var area);
            var accumulator = new TerrainFootprintAccumulator(area, maximumCellTests);
            if (!valid) accumulator.MarkInvalid();
            if (accumulator.CanContinue)
                AccumulateTerrainFootprint(corners, footprint.Center, transform.position.y, ref accumulator);
            sample = accumulator.Build();
            return sample.Status;
        }

        internal void AccumulateTerrainFootprint(ReadOnlySpan<FootprintPoint> worldOffsets,
            Vector2 origin, float seaLevel, ref TerrainFootprintAccumulator accumulator)
        {
            var requestedArea = TerrainFootprintGeometry.Area(worldOffsets);
            if (!accumulator.CanContinue || !(requestedArea > 0d)) return;
            if (!TerrainFootprintGeometry.HasSupportedTransform(transform))
            {
                accumulator.MarkUnsupported();
                return;
            }
            if (!float.IsFinite(worldSize) || !float.IsFinite(seaLevel))
            {
                accumulator.MarkInvalid();
                return;
            }
            if (disposed || colliderHeightMap == null || !(worldSize > 0f))
            {
                accumulator.AddMissing(requestedArea);
                return;
            }

            Span<FootprintPoint> polygon = stackalloc FootprintPoint[TerrainFootprintGeometry.PolygonCapacity];
            var localToWorld = transform.localToWorldMatrix;
            var worldToLocal = transform.worldToLocalMatrix;
            var metrics = new FootprintWorldMetrics(localToWorld, worldToLocal);
            var bounds = TerrainFootprintGeometry.ToLocal(worldOffsets, origin, localToWorld, worldToLocal, polygon);
            AccumulateLocalCells(polygon.Slice(0, worldOffsets.Length), bounds,
                seaLevel, metrics, ref accumulator);
        }

        private void AccumulateLocalCells(ReadOnlySpan<FootprintPoint> polygon, FootprintBounds bounds,
            float seaLevel, FootprintWorldMetrics metrics,
            ref TerrainFootprintAccumulator accumulator)
        {
            var intervals = colliderHeightMap.dimension - 1;
            var spacing = (double)worldSize / intervals;
            var half = worldSize * .5d;
            if (bounds.MaxX <= -half || bounds.MinX >= half || bounds.MaxZ <= -half || bounds.MinZ >= half)
            {
                accumulator.AddMissing(TerrainFootprintGeometry.Area(polygon));
                return;
            }
            var firstX = Math.Max(0, (int)Math.Floor((Math.Max(bounds.MinX, -half) + half) / spacing));
            var lastX = Math.Min(intervals - 1, (int)Math.Ceiling((Math.Min(bounds.MaxX, half) + half) / spacing) - 1);
            var firstZ = Math.Max(0, (int)Math.Floor((Math.Max(bounds.MinZ, -half) + half) / spacing));
            var lastZ = Math.Min(intervals - 1, (int)Math.Ceiling((Math.Min(bounds.MaxZ, half) + half) / spacing) - 1);
            var candidates = (long)(lastX - firstX + 1) * (lastZ - firstZ + 1);
            if (candidates > accumulator.RemainingBudget)
            {
                accumulator.MarkWorkLimit();
                return;
            }
            if (bounds.MinX < -half || bounds.MaxX > half || bounds.MinZ < -half || bounds.MaxZ > half)
            {
                // Outside this map is unknown even if the sliver is smaller than
                // the numerical tolerance used when summing interior cell areas.
                accumulator.AddMissing(double.Epsilon);
            }
            Span<FootprintPoint> clipped = stackalloc FootprintPoint[TerrainFootprintGeometry.PolygonCapacity];
            Span<FootprintPoint> scratch = stackalloc FootprintPoint[TerrainFootprintGeometry.PolygonCapacity];
            var covered = 0d;
            for (var z = firstZ; z <= lastZ; z++)
            for (var x = firstX; x <= lastX; x++)
            {
                if (!accumulator.TryVisitCandidate()) return;
                var cellBounds = new FootprintBounds(x * spacing - half, z * spacing - half,
                    (x + 1) * spacing - half, (z + 1) * spacing - half);
                var count = TerrainFootprintGeometry.ClipToRect(polygon, cellBounds, clipped, scratch);
                var area = TerrainFootprintGeometry.Area(clipped.Slice(0, count));
                if (!(area > 0d)) continue;
                covered += area;
                AccumulateHeightCell(x, z, area * metrics.AreaScale, (float)spacing,
                    seaLevel, metrics, ref accumulator);
            }
            var localArea = TerrainFootprintGeometry.Area(polygon);
            var missingArea = localArea - covered;
            if (missingArea > localArea * .00001d)
                accumulator.AddMissing(missingArea);
        }

        private void AccumulateHeightCell(int x, int z, double area, float spacing,
            float seaLevel, FootprintWorldMetrics metrics, ref TerrainFootprintAccumulator accumulator)
        {
            var h00 = colliderHeightMap.WorldHeightAt(x, z);
            var h10 = colliderHeightMap.WorldHeightAt(x + 1, z);
            var h01 = colliderHeightMap.WorldHeightAt(x, z + 1);
            var h11 = colliderHeightMap.WorldHeightAt(x + 1, z + 1);
            var minimum = (float)(Math.Min(Math.Min(h00, h10), Math.Min(h01, h11))
                * metrics.HeightScale + metrics.HeightOrigin);
            var maximum = (float)(Math.Max(Math.Max(h00, h10), Math.Max(h01, h11))
                * metrics.HeightScale + metrics.HeightOrigin);
            var gx = Math.Max(Math.Abs((double)h10 - h00), Math.Abs((double)h11 - h01)) / spacing;
            var gz = Math.Max(Math.Abs((double)h01 - h00), Math.Abs((double)h11 - h10)) / spacing;
            var slope = metrics.SlopeBound(gx, gz);
            accumulator.AddTerrain(area, minimum, maximum, slope, seaLevel);
        }

        private readonly struct FootprintWorldMetrics
        {
            internal readonly double HeightOrigin, HeightScale, AreaScale;
            private readonly double gradientXX, gradientZZ, gradientXZ;

            internal FootprintWorldMetrics(Matrix4x4 localToWorld, Matrix4x4 worldToLocal)
            {
                HeightOrigin = localToWorld.m13;
                HeightScale = localToWorld.m11;
                AreaScale = Math.Abs((double)localToWorld.m00 * localToWorld.m22
                    - (double)localToWorld.m02 * localToWorld.m20);
                // The inverse transpose maps local height gradients to world XZ.
                // Retain matrix roundoff in the bound instead of assuming exact
                // orthonormality after a hierarchy of floating point yaw rotations.
                double a = worldToLocal.m00, b = worldToLocal.m02;
                double c = worldToLocal.m20, d = worldToLocal.m22;
                gradientXX = a * a + b * b;
                gradientZZ = c * c + d * d;
                gradientXZ = Math.Abs(a * c + b * d);
            }

            internal float SlopeBound(double gx, double gz)
            {
                var squared = gx * gx * gradientXX + gz * gz * gradientZZ
                    + 2d * gx * gz * gradientXZ;
                return (float)(Math.Atan(HeightScale * Math.Sqrt(squared)) * Mathf.Rad2Deg);
            }
        }
    }
}
