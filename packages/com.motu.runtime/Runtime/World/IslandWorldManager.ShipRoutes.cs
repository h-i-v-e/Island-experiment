using System;

namespace Motu.World
{
    public sealed partial class IslandWorldManager
    {
        // Inland desert blocks all vessels. Other terrain is checked where it is resident.
        // This never discovers islands, moves the streaming target, or starts work.
        internal bool IsShipFootprintClear(TerrainFootprint footprint, float seaLevel, float safeDraft)
        {
            Span<FootprintPoint> polygon = stackalloc FootprintPoint[4];
            Span<FootprintPoint> clipped = stackalloc FootprintPoint[TerrainFootprintGeometry.PolygonCapacity];
            Span<FootprintPoint> scratch = stackalloc FootprintPoint[TerrainFootprintGeometry.PolygonCapacity];
            if (!TerrainFootprintGeometry.TryGetCornerOffsets(footprint, polygon, out var bounds, out _)
                || !TryGetFootprintCells(footprint.Center, bounds, out var minimum, out var maximum, out var candidates)
                || candidates > 256) return false;

            for (var z = minimum.Z; z <= maximum.Z; z++)
            for (var x = minimum.X; x <= maximum.X; x++)
            {
                var cell = new WorldSectionCell(x, z);
                var desert = IsDesertCell(cell);
                // A generating entry without a generator is building only a
                // horizon silhouette, so its detailed terrain is still unloaded.
                IslandRuntimeEntry entry = null;
                if (!desert && (!cell.TryGetIslandCell(out var islandCell)
                    || !managedIslands.TryGetValue(islandCell, out entry)
                    || entry.Generator == null)) continue;
                var rect = SectionBounds(cell, footprint.Center);
                var count = TerrainFootprintGeometry.ClipToRect(polygon, rect, clipped, scratch);
                var section = clipped.Slice(0, count);
                var area = TerrainFootprintGeometry.Area(section);
                if (area <= 0d) continue;
                if (desert) return false;
                var accumulator = new TerrainFootprintAccumulator(area, 262144);
                entry.Generator.AccumulateTerrainFootprint(section, footprint.Center, seaLevel, ref accumulator);
                var sample = accumulator.Build();
                if (!sample.IsComplete || !sample.HasTerrain
                    || sample.MaximumHeight >= seaLevel - safeDraft) return false;
            }
            return true;
        }
    }
}
