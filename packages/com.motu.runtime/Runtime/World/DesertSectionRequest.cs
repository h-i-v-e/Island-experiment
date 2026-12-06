using System;
using UnityEngine;

namespace Motu.World
{
    internal readonly struct WorldSectionCell : IEquatable<WorldSectionCell>
    {
        internal readonly long X, Z;

        internal WorldSectionCell(long x, long z)
        {
            X = x;
            Z = z;
        }

        internal double CentreX => X * (double)IslandWorldManager.IslandSizeMetres;
        internal double CentreZ => Z * (double)IslandWorldManager.IslandSizeMetres;

        internal static bool TryFromWorldPosition(Vector3 position, out WorldSectionCell cell)
        {
            var size = (double)IslandWorldManager.IslandSizeMetres;
            var x = Math.Floor((position.x + size * .5d) / size);
            var z = Math.Floor((position.z + size * .5d) / size);
            return TryFromIndices(x, z, out cell);
        }

        internal static bool TryFromIndices(double x, double z, out WorldSectionCell cell)
        {
            // long.MaxValue rounds to 2^63 in a double. Keep the upper bound exclusive.
            if (x >= long.MinValue && x < (double)long.MaxValue
                && z >= long.MinValue && z < (double)long.MaxValue)
            {
                cell = new WorldSectionCell((long)x, (long)z);
                return true;
            }
            cell = default;
            return false;
        }

        internal bool TryGetIslandCell(out Vector2Int islandCell)
        {
            if (X >= int.MinValue && X <= int.MaxValue && Z >= int.MinValue && Z <= int.MaxValue)
            {
                islandCell = new Vector2Int((int)X, (int)Z);
                return true;
            }
            islandCell = default;
            return false;
        }

        internal bool TryOffset(int x, int z, out WorldSectionCell cell)
        {
            if ((x < 0 && X < long.MinValue - x) || (x > 0 && X > long.MaxValue - x)
                || (z < 0 && Z < long.MinValue - z) || (z > 0 && Z > long.MaxValue - z))
            {
                cell = default;
                return false;
            }
            cell = new WorldSectionCell(X + x, Z + z);
            return true;
        }

        internal Vector3 SceneCentre(float y) => new Vector3((float)CentreX, y, (float)CentreZ);

        internal float DistanceFromSection(Vector3 position)
        {
            var half = IslandWorldManager.IslandSizeMetres * .5d;
            var x = Math.Max(Math.Abs(position.x - CentreX) - half, 0d);
            var z = Math.Max(Math.Abs(position.z - CentreZ) - half, 0d);
            return (float)Math.Sqrt(x * x + z * z);
        }

        public bool Equals(WorldSectionCell other) => X == other.X && Z == other.Z;
        public override bool Equals(object other) => other is WorldSectionCell cell && Equals(cell);
        public override int GetHashCode() => HashCode.Combine(X, Z);
    }

    internal readonly struct DesertSectionRequest
    {
        internal readonly WorldSectionCell Cell;
        internal readonly bool InlandSouth;
        internal readonly int Seed, CoastRow;
        internal readonly uint SectionIndex, SectionCount;
        internal readonly long InlandRow;
        internal readonly float MaximumHeightMetres, CoastSinkDepth;

        internal DesertSectionRequest(WorldSectionCell cell, bool inlandSouth, int seed,
            int coastRow, uint sectionIndex, uint sectionCount, long inlandRow,
            float maximumHeightMetres, float coastSinkDepth)
        {
            Cell = cell;
            InlandSouth = inlandSouth;
            Seed = seed;
            CoastRow = coastRow;
            SectionIndex = sectionIndex;
            SectionCount = sectionCount;
            InlandRow = inlandRow;
            MaximumHeightMetres = maximumHeightMetres;
            CoastSinkDepth = coastSinkDepth;
        }

        internal Quaternion WorldRotation => InlandSouth
            ? new Quaternion(0f, 1f, 0f, 0f) : Quaternion.identity;

        internal Vector4 FieldOffset
        {
            get
            {
                var direction = InlandSouth ? -1d : 1d;
                return new Vector4((float)(Cell.CentreX * direction), 0f,
                    (float)(Cell.CentreZ * direction), 0f);
            }
        }
    }
}
