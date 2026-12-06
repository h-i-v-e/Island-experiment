using System;
using Motu.World;
using UnityEngine;

namespace Motu.Islands
{
    public sealed partial class IslandGenerator
    {
        /// <summary>
        /// Assess a world-XZ rectangle using the prepared CPU terrain heightfield.
        /// This does not request terrain, create colliders or change streaming focus.
        /// </summary>
        public TerrainFootprintQueryStatus QueryTerrainFootprint(
            TerrainFootprint footprint,
            out TerrainFootprintSample sample,
            int maximumCellTests = 262144)
        {
            Span<FootprintPoint> polygon = stackalloc FootprintPoint[4];
            var valid = TerrainFootprintGeometry.TryGetCornerOffsets(footprint, polygon, out _, out var area);
            var accumulator = new TerrainFootprintAccumulator(valid ? area : 0d, maximumCellTests);
            if (!valid || maximumCellTests <= 0)
                accumulator.MarkInvalid();
            else if (this == null)
                accumulator.AddMissing(area);
            else
                AccumulateTerrainFootprint(polygon, footprint.Center, transform.position.y, ref accumulator);
            sample = accumulator.Build();
            return sample.Status;
        }

        internal void AccumulateTerrainFootprint(
            ReadOnlySpan<FootprintPoint> worldOffsets,
            Vector2 origin,
            float seaLevel,
            ref TerrainFootprintAccumulator accumulator)
        {
            if (this == null || terrainStreamer == null)
            {
                accumulator.AddMissing(TerrainFootprintGeometry.Area(worldOffsets));
                return;
            }
            if (!HasSupportedTransform())
            {
                accumulator.MarkUnsupported();
                return;
            }
            terrainStreamer.AccumulateTerrainFootprint(worldOffsets, origin, seaLevel, ref accumulator);
        }
    }
}
