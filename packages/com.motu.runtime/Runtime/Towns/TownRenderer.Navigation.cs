using System;
using System.Collections.Generic;
using Motu.Islands;
using UnityEngine;

namespace Motu.Towns
{
    public sealed partial class TownRenderer
    {
        private readonly List<TownNavigationBuilding> navigationBuildings = new();
        internal IReadOnlyList<TownNavigationBuilding> NavigationBuildings => navigationBuildings;
        internal MeshCollider NavigationSupports { get; private set; }

        internal IslandPreparedMesh CopyTownNavigationSupports(Transform navigationSpace)
        {
            var support = NavigationSupports;
            return support != null && support.sharedMesh != null
                ? CopyNavigationMesh(support.sharedMesh, support.transform, navigationSpace) : null;
        }
    }

    internal readonly struct TownNavigationBuilding
    {
        internal readonly TownNavigationPrototype Prototype;
        internal readonly Transform Frame;
        internal readonly Transform Settlement;
        internal readonly TownBuildingKey Key;

        internal TownNavigationBuilding(TownNavigationPrototype prototype, Transform frame, Transform settlement,
            TownBuildingKey key)
        {
            Prototype = prototype;
            Frame = frame;
            Settlement = settlement;
            Key = key;
        }
    }

    internal sealed class TownNavigationPrototype
    {
        private const float FloorY = 0f; // Native floor slabs use the placement plane.
        private const float GroundTolerance = .001f;
        private const float SillTolerance = .025f; // The church leaves have a 20 mm floor gap.

        internal float GroundY => FloorY;
        internal readonly IReadOnlyList<Bounds> Geometry;
        // The union of these prototype-local X/Z rectangles is occupied at ground level.
        internal readonly IReadOnlyList<Rect> Footprint;
        internal readonly IReadOnlyList<Rect> GroundSlabs;
        internal readonly IReadOnlyList<TownNavigationEntrance> Entrances;

        private TownNavigationPrototype(List<Bounds> geometry, List<Rect> footprint, List<Rect> slabs,
            List<TownNavigationEntrance> entrances)
        {
            Geometry = geometry.AsReadOnly();
            Footprint = footprint.AsReadOnly();
            GroundSlabs = slabs.AsReadOnly();
            Entrances = entrances.AsReadOnly();
        }

        internal static TownNavigationPrototype From(TownPrototype source)
        {
            var geometry = new List<Bounds>();
            var seen = new HashSet<Bounds>();
            AddGeometry(source.colliders, geometry, seen, FloorY - GroundTolerance);
            var slabs = GroundSlabsFor(geometry);
            var footprint = GroundFootprint(geometry, slabs);
            // Support boxes above the slab add headroom/interior stair geometry. At ground level
            // the shell already has the actual floor, including the narrower extension slabs.
            AddGeometry(source.support_colliders, geometry, seen, FloorY + GroundTolerance);
            return new TownNavigationPrototype(geometry, footprint, slabs, CollectEntrances(source));
        }

        private static void AddGeometry(TownBox[] boxes, List<Bounds> geometry, HashSet<Bounds> seen, float minimumTop)
        {
            foreach (var box in boxes ?? Array.Empty<TownBox>())
            {
                if (box?.min?.Length != 3 || box.max?.Length != 3) continue;
                var min = TownRenderer.Vector(box.min);
                var max = TownRenderer.Vector(box.max);
                var size = max - min;
                if (max.y < minimumTop || size.x <= 0f || size.y <= 0f || size.z <= 0f) continue;
                var bounds = new Bounds((min + max) * .5f, size);
                if (seen.Add(bounds)) geometry.Add(bounds);
            }
        }

        private static List<Rect> GroundSlabsFor(List<Bounds> geometry)
        {
            var slabs = new List<Rect>();
            foreach (var box in geometry)
                if (box.min.y < FloorY - GroundTolerance && Mathf.Abs(box.max.y - FloorY) <= GroundTolerance)
                    AddFootprint(slabs, box);
            return slabs;
        }

        private static List<Rect> GroundFootprint(List<Bounds> geometry, List<Rect> slabs)
        {
            var footprint = new List<Rect>(slabs);
            // Include protruding ground-level structure such as the church's buttress piers.
            foreach (var box in geometry)
                if (box.min.y <= FloorY + GroundTolerance && box.max.y > FloorY + GroundTolerance)
                    AddFootprint(footprint, box);
            return footprint;
        }

        private static void AddFootprint(List<Rect> footprint, Bounds box)
        {
            var rect = Rect.MinMaxRect(box.min.x, box.min.z, box.max.x, box.max.z);
            foreach (var region in footprint)
            {
                if (rect.xMin >= region.xMin - GroundTolerance && rect.xMax <= region.xMax + GroundTolerance
                    && rect.yMin >= region.yMin - GroundTolerance && rect.yMax <= region.yMax + GroundTolerance)
                    return;
            }
            footprint.Add(rect);
        }

        private static List<TownNavigationEntrance> CollectEntrances(TownPrototype source)
        {
            var doors = source.doors ?? Array.Empty<TownDoorData>();
            var entrances = new List<TownNavigationEntrance>();
            var left = source.is_church ? Array.Find(doors, door => door?.id == "entrance-left" && IsEntranceLeaf(door)) : null;
            var right = left != null ? Array.Find(doors, door => door?.id == "entrance-right" && IsEntranceLeaf(door)) : null;
            foreach (var door in doors)
            {
                if (!IsEntranceLeaf(door) || door == right) continue;
                if (TryMeasureEntrance(door, door == left ? right : null, out var entrance)) entrances.Add(entrance);
            }
            return entrances;
        }

        private static bool IsEntranceLeaf(TownDoorData door) => door?.exterior == true && door.hinge?.Length == 3
            && Mathf.Abs(door.hinge[2] - FloorY) <= SillTolerance && door.width > 0f && door.height > 0f
            && Mathf.Abs(door.swing_angle) > Mathf.Epsilon;

        private static bool TryMeasureEntrance(TownDoorData first, TownDoorData second, out TownNavigationEntrance entrance)
        {
            var facing = ClosedRotation(first) * Vector3.right;
            // Exterior swings turn inward with opposite signs for the two hinge sides.
            var across = new Vector3(Mathf.Round(facing.x), 0f, Mathf.Round(facing.z)) * Mathf.Sign(first.swing_angle);
            var outward = Vector3.Cross(Vector3.up, across);
            var hinge = TownRenderer.Vector(first.hinge);
            var start = Vector3.Dot(hinge, across);
            var end = start + Vector3.Dot(facing, across) * first.width;
            var low = Mathf.Min(start, end);
            var high = Mathf.Max(start, end);
            var height = OpeningHeight(first);
            if (second != null)
            {
                var otherStart = Vector3.Dot(TownRenderer.Vector(second.hinge), across);
                var otherEnd = otherStart + Vector3.Dot(ClosedRotation(second) * Vector3.right, across) * second.width;
                low = Mathf.Min(low, Mathf.Min(otherStart, otherEnd));
                high = Mathf.Max(high, Mathf.Max(otherStart, otherEnd));
                height = Mathf.Min(height, OpeningHeight(second));
            }

            var centre = (low + high) * .5f;
            TrimOpenLeaf(first, across, centre, ref low, ref high);
            if (second != null) TrimOpenLeaf(second, across, centre, ref low, ref high);
            var threshold = hinge + across * ((low + high) * .5f - start);
            threshold.y = FloorY;
            entrance = new TownNavigationEntrance(first.id, threshold, outward, high - low, height);
            return entrance.Width > 0f && entrance.Height > 0f;
        }

        private static Quaternion ClosedRotation(TownDoorData door) =>
            Quaternion.Euler(0f, -door.closed_angle * Mathf.Rad2Deg, 0f);

        private static float OpeningHeight(TownDoorData door)
        {
            var height = door.height;
            // The church leaf follows the masonry arch. Use the shortest section so the
            // reported width also has at least the reported headroom near the jambs.
            foreach (var section in door.collision_sections ?? Array.Empty<TownBox>())
                height = Mathf.Min(height, section.max[2]);
            return door.hinge[2] + height - FloorY;
        }

        private static void TrimOpenLeaf(TownDoorData door, Vector3 across, float centre, ref float low, ref float high)
        {
            var hinge = Vector3.Dot(TownRenderer.Vector(door.hinge), across);
            var rotation = Quaternion.Euler(0f, -(door.closed_angle + door.swing_angle) * Mathf.Rad2Deg, 0f);
            var acrossLeaf = Vector3.Dot(rotation * Vector3.right, across) * door.width;
            var acrossDepth = Vector3.Dot(rotation * Vector3.forward, across);
            var panel = hinge + acrossDepth * door.depth_offset;
            var halfDepth = Mathf.Abs(acrossDepth) * door.thickness * .5f;
            if (hinge < centre) low = Mathf.Max(low, panel + Mathf.Max(0f, acrossLeaf) + halfDepth);
            else high = Mathf.Min(high, panel + Mathf.Min(0f, acrossLeaf) - halfDepth);
        }
    }

    internal readonly struct TownNavigationEntrance
    {
        internal readonly string DoorId;
        internal readonly Vector3 Threshold, Outward;
        internal readonly float Width, Height;

        internal TownNavigationEntrance(string doorId, Vector3 threshold, Vector3 outward, float width, float height)
        {
            DoorId = doorId;
            Threshold = threshold;
            Outward = outward;
            Width = width;
            Height = height;
        }
    }
}
