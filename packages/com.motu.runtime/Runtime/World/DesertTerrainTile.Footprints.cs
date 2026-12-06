using System;
using UnityEngine;

namespace Motu.World
{
    internal sealed partial class DesertTerrainTile
    {
        internal void AccumulateTerrainFootprint(ReadOnlySpan<FootprintPoint> worldOffsets,
            Vector2 origin, float seaLevel, ref TerrainFootprintAccumulator accumulator)
        {
            var requestedArea = TerrainFootprintGeometry.Area(worldOffsets);
            if (!accumulator.CanContinue || !(requestedArea > 0d)) return;
            if (groundVertices == null)
            {
                accumulator.AddMissing(requestedArea);
                return;
            }
            if (!TerrainFootprintGeometry.HasSupportedTransform(transform))
            {
                accumulator.MarkUnsupported();
                return;
            }

            Span<FootprintPoint> polygon = stackalloc FootprintPoint[TerrainFootprintGeometry.PolygonCapacity];
            var localToWorld = transform.localToWorldMatrix;
            var bounds = TerrainFootprintGeometry.ToLocal(worldOffsets, origin, localToWorld,
                transform.worldToLocalMatrix, polygon);
            AccumulateFootprintCells(polygon.Slice(0, worldOffsets.Length), bounds,
                localToWorld, seaLevel, ref accumulator);
        }

        private void AccumulateFootprintCells(ReadOnlySpan<FootprintPoint> polygon, FootprintBounds bounds,
            Matrix4x4 localToWorld, float seaLevel, ref TerrainFootprintAccumulator accumulator)
        {
            var halfSize = (double)groundVertices[^1].x;
            var spacing = 2d * halfSize / Intervals;
            var firstX = (int)Math.Floor(Math.Clamp((bounds.MinX + halfSize) / spacing, 0d, Intervals));
            var firstZ = (int)Math.Floor(Math.Clamp((bounds.MinZ + halfSize) / spacing, 0d, Intervals));
            var lastX = (int)Math.Ceiling(Math.Clamp((bounds.MaxX + halfSize) / spacing, 0d, Intervals)) - 1;
            var lastZ = (int)Math.Ceiling(Math.Clamp((bounds.MaxZ + halfSize) / spacing, 0d, Intervals)) - 1;
            if (bounds.MinX < -halfSize || bounds.MaxX > halfSize || bounds.MinZ < -halfSize || bounds.MaxZ > halfSize)
                accumulator.AddMissing(double.Epsilon);

            Span<FootprintPoint> clipped = stackalloc FootprintPoint[TerrainFootprintGeometry.PolygonCapacity];
            Span<FootprintPoint> scratch = stackalloc FootprintPoint[TerrainFootprintGeometry.PolygonCapacity];
            var requestedArea = TerrainFootprintGeometry.Area(polygon);
            var areaScale = Math.Abs((double)localToWorld.m00 * localToWorld.m22
                - (double)localToWorld.m02 * localToWorld.m20);
            var coveredArea = 0d;
            for (var z = firstZ; z <= lastZ; z++)
            for (var x = firstX; x <= lastX; x++)
            {
                if (!accumulator.TryVisitCandidate()) return;
                var cellBounds = new FootprintBounds(x * spacing - halfSize, z * spacing - halfSize,
                    (x + 1) * spacing - halfSize, (z + 1) * spacing - halfSize);
                var count = TerrainFootprintGeometry.ClipToRect(polygon, cellBounds, clipped, scratch);
                var area = TerrainFootprintGeometry.Area(clipped.Slice(0, count));
                if (!(area > 0d)) continue;
                coveredArea += area;
                var cell = new GroundCell(groundVertices, x, z);
                AccumulateFootprintCell(cell, (float)spacing, localToWorld.m13, seaLevel, area * areaScale,
                    ref accumulator);
            }
            var missingArea = requestedArea - coveredArea;
            if (missingArea > requestedArea * .00001d) accumulator.AddMissing(missingArea);
        }

        private static void AccumulateFootprintCell(GroundCell cell, float spacing, float baseY,
            float seaLevel, double area, ref TerrainFootprintAccumulator accumulator)
        {
            // Like the coastal footprint query, report conservative extrema over each
            // intersected grid cell. Its two flat triangle normals give the slope bound.
            var minimum = Mathf.Min(Mathf.Min(cell.H00, cell.H10), Mathf.Min(cell.H01, cell.H11));
            var maximum = Mathf.Max(Mathf.Max(cell.H00, cell.H10), Mathf.Max(cell.H01, cell.H11));
            cell.Sample(0f, 0f, spacing, out _, out var lowerNormal);
            cell.Sample(1f, 1f, spacing, out _, out var upperNormal);
            var slope = Mathf.Acos(Mathf.Min(lowerNormal.y, upperNormal.y)) * Mathf.Rad2Deg;
            accumulator.AddTerrain(area, baseY + minimum, baseY + maximum, slope, seaLevel);
        }
    }
}
