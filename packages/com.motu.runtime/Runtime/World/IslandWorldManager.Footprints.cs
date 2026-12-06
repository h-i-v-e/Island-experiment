using System;
using UnityEngine;

namespace Motu.World
{
    public sealed partial class IslandWorldManager
    {
        /// <summary>
        /// Assess an oriented world-XZ footprint across all intersected sections.
        /// Missing expected terrain is incomplete; known open sea is reported separately.
        /// This read-only query never changes the streaming target or requests generation.
        /// </summary>
        public TerrainFootprintQueryStatus QueryTerrainFootprint(
            TerrainFootprint footprint,
            out TerrainFootprintSample sample,
            int maximumCellTests = 262144)
        {
            Span<FootprintPoint> polygon = stackalloc FootprintPoint[4];
            var valid = TerrainFootprintGeometry.TryGetCornerOffsets(footprint, polygon, out var bounds, out var area);
            var accumulator = new TerrainFootprintAccumulator(valid ? area : 0d, maximumCellTests);
            if (!valid || maximumCellTests <= 0
                || !TryGetFootprintCells(footprint.Center, bounds, out var minimum, out var maximum, out var candidates))
                accumulator.MarkInvalid();
            else if (this == null)
                accumulator.AddMissing(area);
            else if (candidates > maximumCellTests)
                accumulator.MarkWorkLimit();
            else
                AccumulateFootprintSections(polygon, footprint.Center, minimum, maximum, ref accumulator);
            sample = accumulator.Build();
            return sample.Status;
        }

        private void AccumulateFootprintSections(
            ReadOnlySpan<FootprintPoint> polygon,
            Vector2 origin,
            WorldSectionCell minimum,
            WorldSectionCell maximum,
            ref TerrainFootprintAccumulator accumulator)
        {
            Span<FootprintPoint> clipped = stackalloc FootprintPoint[TerrainFootprintGeometry.PolygonCapacity];
            Span<FootprintPoint> scratch = stackalloc FootprintPoint[TerrainFootprintGeometry.PolygonCapacity];
            var seaLevel = SeaLevelWorldY();
            if (!float.IsFinite(seaLevel))
            {
                accumulator.MarkInvalid();
                return;
            }
            for (var z = minimum.Z; z <= maximum.Z && accumulator.CanContinue; z++)
            for (var x = minimum.X; x <= maximum.X && accumulator.CanContinue; x++)
            {
                if (!accumulator.TryVisitCandidate()) return;
                var cell = new WorldSectionCell(x, z);
                var rect = SectionBounds(cell, origin);
                var count = TerrainFootprintGeometry.ClipToRect(polygon, rect, clipped, scratch);
                if (count < 3) continue;
                var section = clipped.Slice(0, count);
                var area = TerrainFootprintGeometry.Area(section);
                if (area > 0d)
                    AccumulateFootprintSection(cell, section, origin, area, seaLevel, ref accumulator);
            }
        }

        private void AccumulateFootprintSection(
            WorldSectionCell cell,
            ReadOnlySpan<FootprintPoint> polygon,
            Vector2 origin,
            double area,
            float seaLevel,
            ref TerrainFootprintAccumulator accumulator)
        {
            if (IsDesertCell(cell))
            {
                var desert = GetDesertTile(cell);
                if (desert != null) desert.AccumulateTerrainFootprint(polygon, origin, seaLevel, ref accumulator);
                else accumulator.AddMissing(area);
            }
            else if (!cell.TryGetIslandCell(out var islandCell)) accumulator.AddMissing(area);
            else if (managedIslands.TryGetValue(islandCell, out var entry) && entry.Generator != null)
                entry.Generator.AccumulateTerrainFootprint(polygon, origin, seaLevel, ref accumulator);
            else if (IslandGenerationRequestFactory != null && !HasIsland(islandCell))
                accumulator.AddOpenSea(area);
            else
                accumulator.AddMissing(area);
        }

        private static bool TryGetFootprintCells(
            Vector2 origin,
            FootprintBounds bounds,
            out WorldSectionCell minimum,
            out WorldSectionCell maximum,
            out double candidates)
        {
            var half = IslandSizeMetres * .5d;
            var minX = Math.Floor((origin.x + bounds.MinX + half) / IslandSizeMetres);
            var minZ = Math.Floor((origin.y + bounds.MinZ + half) / IslandSizeMetres);
            var maxX = Math.Ceiling((origin.x + bounds.MaxX + half) / IslandSizeMetres) - 1d;
            var maxZ = Math.Ceiling((origin.y + bounds.MaxZ + half) / IslandSizeMetres) - 1d;
            minimum = maximum = default;
            candidates = 0d;
            if (maxX < minX || maxZ < minZ
                || !WorldSectionCell.TryFromIndices(minX, minZ, out minimum)
                || !WorldSectionCell.TryFromIndices(maxX, maxZ, out maximum)
                || !HasRepresentableCellBounds(minX, maxX) || !HasRepresentableCellBounds(minZ, maxZ))
                return false;
            candidates = (maxX - minX + 1d) * (maxZ - minZ + 1d);
            return true;
        }

        private static FootprintBounds SectionBounds(WorldSectionCell cell, Vector2 origin)
        {
            var half = IslandSizeMetres * .5d;
            var x = cell.CentreX - origin.x;
            var z = cell.CentreZ - origin.y;
            return new FootprintBounds(x - half, z - half, x + half, z + half);
        }

        private static bool HasRepresentableCellBounds(double minimum, double maximum)
        {
            // Scene tile roots still use float transforms. Keep the fail-closed
            // precision guard even though the footprint itself uses doubles.
            var lower = minimum * IslandSizeMetres - IslandSizeMetres * .5d;
            var upper = maximum * IslandSizeMetres + IslandSizeMetres * .5d;
            return (double)(float)lower == lower && (double)(float)upper == upper;
        }
    }
}
