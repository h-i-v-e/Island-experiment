using System;
using UnityEngine;

namespace Motu.World
{
    internal readonly struct FootprintPoint
    {
        internal readonly double X, Z;

        internal FootprintPoint(double x, double z)
        {
            X = x;
            Z = z;
        }

        internal double this[int axis] => axis == 0 ? X : Z;
    }

    internal readonly struct FootprintBounds
    {
        internal readonly double MinX, MinZ, MaxX, MaxZ;

        internal FootprintBounds(double minX, double minZ, double maxX, double maxZ)
        {
            MinX = minX;
            MinZ = minZ;
            MaxX = maxX;
            MaxZ = maxZ;
        }
    }

    internal static class TerrainFootprintGeometry
    {
        internal const int PolygonCapacity = 16;

        internal static bool TryGetCornerOffsets(TerrainFootprint footprint, Span<FootprintPoint> corners,
            out FootprintBounds bounds, out double area)
        {
            bounds = default;
            area = 0d;
            if (corners.Length < 4 || !float.IsFinite(footprint.Center.x) || !float.IsFinite(footprint.Center.y)
                || !float.IsFinite(footprint.Size.x) || !float.IsFinite(footprint.Size.y)
                || !float.IsFinite(footprint.YawDegrees) || footprint.Size.x <= 0f || footprint.Size.y <= 0f)
                return false;

            var yaw = footprint.YawDegrees % 360d * (Math.PI / 180d);
            var cosine = Math.Cos(yaw);
            var sine = Math.Sin(yaw);
            var rightX = cosine * footprint.Size.x * .5d;
            var rightZ = -sine * footprint.Size.x * .5d;
            var forwardX = sine * footprint.Size.y * .5d;
            var forwardZ = cosine * footprint.Size.y * .5d;
            // Keep offsets relative to the requested centre, so a distant footprint
            // has the same geometry as an identical footprint at the origin.
            corners[0] = new FootprintPoint(-rightX - forwardX, -rightZ - forwardZ);
            corners[1] = new FootprintPoint(rightX - forwardX, rightZ - forwardZ);
            corners[2] = new FootprintPoint(rightX + forwardX, rightZ + forwardZ);
            corners[3] = new FootprintPoint(-rightX + forwardX, -rightZ + forwardZ);
            var halfX = Math.Abs(rightX) + Math.Abs(forwardX);
            var halfZ = Math.Abs(rightZ) + Math.Abs(forwardZ);
            bounds = new FootprintBounds(-halfX, -halfZ, halfX, halfZ);
            area = Area(corners.Slice(0, 4));
            return area > 0d && halfX * 2d <= float.MaxValue && halfZ * 2d <= float.MaxValue;
        }

        internal static FootprintBounds ToLocal(ReadOnlySpan<FootprintPoint> worldOffsets,
            Vector2 origin, Matrix4x4 localToWorld, Matrix4x4 worldToLocal, Span<FootprintPoint> local)
        {
            var originX = origin.x - (double)localToWorld.m03;
            var originZ = origin.y - (double)localToWorld.m23;
            var minX = double.PositiveInfinity;
            var minZ = double.PositiveInfinity;
            var maxX = double.NegativeInfinity;
            var maxZ = double.NegativeInfinity;
            for (var i = 0; i < worldOffsets.Length; i++)
            {
                var relativeX = originX + worldOffsets[i].X;
                var relativeZ = originZ + worldOffsets[i].Z;
                var x = worldToLocal.m00 * relativeX + worldToLocal.m02 * relativeZ;
                var z = worldToLocal.m20 * relativeX + worldToLocal.m22 * relativeZ;
                local[i] = new FootprintPoint(x, z);
                minX = Math.Min(minX, x);
                minZ = Math.Min(minZ, z);
                maxX = Math.Max(maxX, x);
                maxZ = Math.Max(maxZ, z);
            }
            return new FootprintBounds(minX, minZ, maxX, maxZ);
        }

        // Input, output and scratch must not overlap. Successive clips preserve
        // convexity; a footprint clipped by section and grid rectangles fits 16 vertices.
        internal static int ClipToRect(ReadOnlySpan<FootprintPoint> polygon, FootprintBounds rectangle,
            Span<FootprintPoint> output, Span<FootprintPoint> scratch)
        {
            polygon.CopyTo(output);
            var count = ClipAxis(output.Slice(0, polygon.Length), scratch, 0, rectangle.MinX, true);
            count = ClipAxis(scratch.Slice(0, count), output, 0, rectangle.MaxX, false);
            count = ClipAxis(output.Slice(0, count), scratch, 1, rectangle.MinZ, true);
            return ClipAxis(scratch.Slice(0, count), output, 1, rectangle.MaxZ, false);
        }

        private static int ClipAxis(ReadOnlySpan<FootprintPoint> input, Span<FootprintPoint> output,
            int axis, double boundary, bool keepGreater)
        {
            if (input.Length == 0) return 0;
            var count = 0;
            var previous = input[input.Length - 1];
            var previousInside = keepGreater ? previous[axis] >= boundary : previous[axis] <= boundary;
            foreach (var current in input)
            {
                var inside = keepGreater ? current[axis] >= boundary : current[axis] <= boundary;
                if (inside != previousInside)
                {
                    var t = (boundary - previous[axis]) / (current[axis] - previous[axis]);
                    output[count++] = axis == 0
                        ? new FootprintPoint(boundary, previous.Z + t * (current.Z - previous.Z))
                        : new FootprintPoint(previous.X + t * (current.X - previous.X), boundary);
                }
                if (inside) output[count++] = current;
                previous = current;
                previousInside = inside;
            }
            return count;
        }

        internal static double Area(ReadOnlySpan<FootprintPoint> polygon)
        {
            if (polygon.Length < 3) return 0d;
            // Translate before the products so large world coordinates do not
            // cancel a small building's area in the shoelace formula.
            var origin = polygon[0];
            var sum = 0d;
            for (var i = 1; i + 1 < polygon.Length; i++)
            {
                var a = polygon[i];
                var b = polygon[i + 1];
                sum += (a.X - origin.X) * (b.Z - origin.Z) - (a.Z - origin.Z) * (b.X - origin.X);
            }
            return Math.Abs(sum) * .5d;
        }

        internal static bool HasSupportedTransform(Transform owner)
        {
            var matrix = owner.localToWorldMatrix;
            var scale = owner.lossyScale;
            return float.IsFinite(owner.position.x) && float.IsFinite(owner.position.y) && float.IsFinite(owner.position.z)
                && Mathf.Approximately(scale.x, 1f) && Mathf.Approximately(scale.y, 1f)
                && Mathf.Approximately(scale.z, 1f) && matrix.m11 > 0f
                && matrix.m01 == 0f && matrix.m21 == 0f && matrix.m10 == 0f && matrix.m12 == 0f
                && float.IsFinite(matrix.m00) && float.IsFinite(matrix.m02)
                && float.IsFinite(matrix.m20) && float.IsFinite(matrix.m22)
                && Math.Abs((double)matrix.m00 * matrix.m02 + (double)matrix.m20 * matrix.m22) < .00001d;
        }
    }
}
