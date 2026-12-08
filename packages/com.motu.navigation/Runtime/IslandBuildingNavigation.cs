using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Threading;
using System.Threading.Tasks;
using Motu.Islands;
using Motu.Towns;
using UnityEngine;
using UnityEngine.AI;
using UnityEngine.Profiling;
using static Motu.Rendering.UnityObjectLifetime;

namespace Motu.Navigation
{
    internal sealed class IslandBuildingNavigation
    {
        // The NPC's physical capsule is smaller than the shared island bake profile.
        private const float WalkerRadius = .30f;
        private const float WalkerHeight = 1.80f;
        private const float Clearance = .02f;
        private const float IndoorVoxelSize = .08f;
        private const float MaximumEntranceReach = 1.55f;
        private const float FoundationCellSize = 8f;
        private const float ActivePointTolerance = .05f;

        // Only the data being sampled is registered here, with the island build
        // gate held. No staged registration survives a yield.
        private static readonly Vector3 StagingOrigin = Vector3.down * 4096f;

        private sealed class Prototype
        {
            internal NavMeshData data;
            internal readonly List<Entrance> entrances = new List<Entrance>();
        }

        private readonly struct Entrance
        {
            internal readonly Vector3 inside, threshold, outward;
            internal readonly float sideClearance;
            internal readonly Vector3? tripAnchor;

            internal Entrance(Vector3 inside, Vector3 threshold, Vector3 outward, float sideClearance,
                Vector3? tripAnchor)
            {
                this.inside = inside;
                this.threshold = threshold;
                this.outward = outward;
                this.sideClearance = sideClearance;
                this.tripAnchor = tripAnchor;
            }
        }

        private sealed class Placement
        {
            internal TownNavigationPrototype source;
            internal Transform frame, settlement;
            internal TownBuildingKey key;
            internal Vector3 position;
            internal Quaternion rotation;
            internal float scale;
            internal NavMeshData data;
            internal NavMeshDataInstance instance;
            internal Vector3 registeredPosition;
            internal Quaternion registeredRotation;
            internal int firstLink, endLink;

            internal Vector3 TransformPoint(Vector3 point) => position + rotation * point;
        }

        private readonly struct BuildingLink
        {
            internal readonly NavMeshLinkData data;
            internal readonly Vector3? tripAnchor;

            internal BuildingLink(NavMeshLinkData data, Vector3? tripAnchor)
            {
                this.data = data;
                this.tripAnchor = tripAnchor;
            }
        }

        private readonly List<Placement> placements = new List<Placement>();
        private readonly List<NavMeshBuildSource> footprints = new List<NavMeshBuildSource>();
        private readonly Dictionary<(TownNavigationPrototype, float), Prototype> prototypes
            = new Dictionary<(TownNavigationPrototype, float), Prototype>();
        private readonly List<BuildingLink> links = new List<BuildingLink>();
        private readonly List<NavMeshLinkInstance> linkInstances = new List<NavMeshLinkInstance>();
        private bool registered;

        internal IslandBuildingNavigation(TownRenderer town, Transform navigationSpace)
        {
            var toNavigation = navigationSpace.worldToLocalMatrix;
            var inverseRotation = Quaternion.Inverse(navigationSpace.rotation);
            foreach (var building in town.NavigationBuildings)
            {
                var frame = building.Frame;
                var scale = frame.lossyScale;
                if (scale.x <= 0f || (scale - Vector3.one * scale.x).sqrMagnitude > 1e-6f) continue;
                var placement = new Placement
                {
                    source = building.Prototype,
                    frame = frame,
                    settlement = building.Settlement,
                    key = building.Key,
                    position = toNavigation.MultiplyPoint3x4(frame.position),
                    rotation = inverseRotation * frame.rotation,
                    scale = scale.x,
                };
                if ((placement.rotation * Vector3.up - Vector3.up).sqrMagnitude > 1e-6f) continue;
                placements.Add(placement);
            }
        }

        internal void PrepareExteriorModifiers(IslandPreparedMesh supports, float minimumHeight, CancellationToken token)
        {
            var supportGrid = IndexSupportVertices(supports, token);
            foreach (var placement in placements)
            {
                token.ThrowIfCancellationRequested();
                var floor = placement.source.GroundY * placement.scale;
                foreach (var rect in placement.source.Footprint)
                {
                    // Mask from the fitted masonry's bearing depth. Caves can
                    // remain walkable below the foundations.
                    var low = Mathf.Max(minimumHeight - placement.position.y,
                        FittedBottom(supportGrid, placement, rect, floor) - Clearance);
                    var high = floor + WalkerHeight;
                    if (low >= high) continue;
                    var centre = new Vector3(rect.center.x * placement.scale, (low + high) * .5f,
                        rect.center.y * placement.scale);
                    footprints.Add(new NavMeshBuildSource
                    {
                        shape = NavMeshBuildSourceShape.ModifierBox, area = 1,
                        transform = Matrix4x4.TRS(placement.TransformPoint(centre), placement.rotation, Vector3.one),
                        size = new Vector3(rect.width * placement.scale, high - low, rect.height * placement.scale),
                    });
                }
            }
        }

        private static Dictionary<Vector2Int, List<Vector3>> IndexSupportVertices(IslandPreparedMesh supports,
            CancellationToken token)
        {
            if (supports == null) return null;
            var cells = new Dictionary<Vector2Int, List<Vector3>>();
            for (var i = 0; i < supports.vertices.Length; i++)
            {
                if (i % 1024 == 0) token.ThrowIfCancellationRequested();
                var point = supports.vertices[i];
                var key = FoundationCell(point.x, point.z);
                if (!cells.TryGetValue(key, out var vertices)) cells.Add(key, vertices = new List<Vector3>());
                vertices.Add(point);
            }
            return cells;
        }

        private static Vector2Int FoundationCell(float x, float z) => new Vector2Int(
            Mathf.FloorToInt(x / FoundationCellSize), Mathf.FloorToInt(z / FoundationCellSize));

        private static float FittedBottom(Dictionary<Vector2Int, List<Vector3>> supports,
            Placement placement, Rect footprint, float floor)
        {
            var bottom = floor - .75f;
            if (supports == null) return bottom;
            // The plinth extends past the shell's true occupied footprint.
            // The apron is used only to locate support vertices, never as a
            // horizontal mask over the nearby landing.
            const float apron = .45f;
            var local = Rect.MinMaxRect(footprint.xMin * placement.scale - apron, footprint.yMin * placement.scale - apron,
                footprint.xMax * placement.scale + apron, footprint.yMax * placement.scale + apron);
            var inverse = Quaternion.Inverse(placement.rotation);
            var centre = placement.TransformPoint(new Vector3(local.center.x, floor, local.center.y));
            var extent = local.size.magnitude * .5f;
            var first = FoundationCell(centre.x - extent, centre.z - extent);
            var last = FoundationCell(centre.x + extent, centre.z + extent);
            for (var z = first.y; z <= last.y; z++)
                for (var x = first.x; x <= last.x; x++)
                {
                    if (!supports.TryGetValue(new Vector2Int(x, z), out var vertices)) continue;
                    foreach (var vertex in vertices)
                    {
                        var point = inverse * (vertex - placement.position);
                        if (local.Contains(new Vector2(point.x, point.z))) bottom = Mathf.Min(bottom, point.y);
                    }
                }
            return bottom;
        }

        internal void AddExteriorModifiers(IslandNavigationSources sources)
        {
            foreach (var footprint in footprints) sources.AddModifier(footprint);
        }

        internal async Task BuildAsync(NavMeshBuildSettings exterior, float chunkSize,
            Func<Vector2Int, NavMeshData> chunkAt, IslandNavigationBuildReport report, CancellationToken token)
        {
            var indoor = exterior;
            indoor.voxelSize = Mathf.Min(IndoorVoxelSize, exterior.voxelSize);
            indoor.minRegionArea = 0f;
            var filter = new NavMeshQueryFilter { agentTypeID = exterior.agentTypeID, areaMask = 1 };
            var total = Stopwatch.StartNew();
            var slice = Stopwatch.StartNew();
            foreach (var placement in placements)
            {
                token.ThrowIfCancellationRequested();
                var key = (placement.source, placement.scale);
                if (!prototypes.TryGetValue(key, out var prototype))
                {
                    prototype = new Prototype();
                    prototypes.Add(key, prototype);
                    Bake(prototype, placement.source, placement.scale, indoor, filter);
                    if (prototype.data != null)
                    {
                        report.buildingPrototypes++;
                        report.navMeshReportedBytes += Profiler.GetRuntimeMemorySizeLong(prototype.data);
                    }
                }
                if (prototype.entrances.Count != 0)
                    Connect(placement, prototype, exterior, chunkSize, chunkAt, filter, report);
                if (slice.Elapsed.TotalMilliseconds >= 2)
                {
                    await Task.Yield();
                    slice.Restart();
                }
            }
            report.buildingLinks = links.Count;
            report.buildingMilliseconds = total.Elapsed.TotalMilliseconds;
        }

        private static void Bake(Prototype prototype, TownNavigationPrototype source, float scale,
            NavMeshBuildSettings settings, NavMeshQueryFilter filter)
        {
            if (source.Geometry.Count == 0 || source.Entrances.Count == 0) return;
            var floor = source.GroundY * scale;
            var sources = new List<NavMeshBuildSource>(source.Geometry.Count);
            var bounds = new Bounds(source.Geometry[0].center * scale, Vector3.zero);
            foreach (var box in source.Geometry)
            {
                var top = box.max.y * scale;
                // Bake the ground plate. Keep the other solids as headroom and
                // wall obstacles; their tops can never become upper-floor paths.
                sources.Add(new NavMeshBuildSource
                {
                    shape = NavMeshBuildSourceShape.Box,
                    transform = Matrix4x4.Translate(box.center * scale),
                    size = box.size * scale,
                    area = Mathf.Abs(top - floor) <= Clearance ? 0 : 1,
                });
                bounds.Encapsulate(box.min * scale);
                bounds.Encapsulate(box.max * scale);
            }
            var lower = bounds.min - Vector3.one * settings.voxelSize * 2f;
            var upper = bounds.max + Vector3.one * settings.voxelSize * 2f;
            lower.y = Mathf.Min(lower.y, floor - settings.voxelSize * 2f);
            upper.y = floor + settings.agentHeight + settings.voxelSize * 2f;
            bounds.SetMinMax(lower, upper);
            prototype.data = NavMeshBuilder.BuildNavMeshData(settings, sources, bounds, Vector3.zero, Quaternion.identity);
            if (prototype.data == null) return;
            prototype.data.name = "Building entrance floor navigation";
            var instance = NavMesh.AddNavMeshData(prototype.data, StagingOrigin, Quaternion.identity);
            try
            {
                if (!instance.valid) return;
                foreach (var door in source.Entrances)
                {
                    var lateral = Mathf.Min(.15f, door.Width * scale * .5f - WalkerRadius - Clearance);
                    if (lateral <= 0f || door.Height * scale < WalkerHeight + Clearance) continue;
                    var threshold = door.Threshold * scale;
                    var outward = door.Outward;
                    var insideSearch = threshold - outward * (settings.agentRadius + settings.voxelSize * 2f);
                    var levelTolerance = settings.voxelSize * 1.5f + Clearance;
                    if (!TrySample(StagingOrigin + insideSearch, threshold + StagingOrigin, -outward,
                            lateral, levelTolerance, settings.voxelSize * 2.5f, filter, out var inside)) continue;
                    var anchor = FindTripAnchor(source, scale, inside, outward, settings.voxelSize, filter);
                    prototype.entrances.Add(new Entrance(inside - StagingOrigin, threshold, outward, lateral, anchor));
                }
            }
            finally { if (instance.valid) instance.Remove(); }
        }

        private static Vector3? FindTripAnchor(TownNavigationPrototype source, float scale,
            Vector3 inside, Vector3 outward, float voxelSize, NavMeshQueryFilter filter)
        {
            // Select a point clear of the doorway while only the building floor is staged.
            for (var inset = .75f; inset >= .25f; inset -= .25f)
            {
                var target = inside - outward * inset;
                if (!NavMesh.SamplePosition(target, out var hit, voxelSize * 1.5f, filter)
                    || NavMesh.Raycast(inside, hit.position, out _, filter)) continue;
                var local = (hit.position - StagingOrigin) / scale;
                var point = new Vector2(local.x, local.z);
                foreach (var slab in source.GroundSlabs)
                    if (slab.Contains(point)) return hit.position - StagingOrigin;
            }
            return null;
        }

        private void Connect(Placement placement, Prototype prototype, NavMeshBuildSettings exterior,
            float chunkSize, Func<Vector2Int, NavMeshData> chunkAt, NavMeshQueryFilter filter,
            IslandNavigationBuildReport report)
        {
            // Register only chunks that can contain an exterior endpoint. The
            // interior mesh is absent while we verify the outside of this door.
            var queryBounds = new Bounds(placement.TransformPoint(prototype.entrances[0].threshold), Vector3.zero);
            foreach (var entrance in prototype.entrances)
            {
                queryBounds.Encapsulate(placement.TransformPoint(entrance.threshold));
                queryBounds.Encapsulate(placement.TransformPoint(entrance.threshold + entrance.outward * MaximumEntranceReach));
            }
            queryBounds.Expand(.4f);
            var min = queryBounds.min;
            var max = queryBounds.max;
            var temporary = new List<NavMeshDataInstance>();
            try
            {
                for (var z = Mathf.FloorToInt(min.z / chunkSize); z <= Mathf.FloorToInt(max.z / chunkSize); z++)
                    for (var x = Mathf.FloorToInt(min.x / chunkSize); x <= Mathf.FloorToInt(max.x / chunkSize); x++)
                    {
                        var chunk = chunkAt(new Vector2Int(x, z));
                        if (chunk != null) temporary.Add(NavMesh.AddNavMeshData(chunk, StagingOrigin, Quaternion.identity));
                    }
                placement.firstLink = links.Count;
                foreach (var entrance in prototype.entrances)
                {
                    var outward = placement.rotation * entrance.outward;
                    var threshold = StagingOrigin + placement.TransformPoint(entrance.threshold);
                    var inside = placement.TransformPoint(entrance.inside);
                    if (!TryExterior(placement, threshold, outward, entrance.sideClearance,
                            StagingOrigin.y + inside.y, exterior, filter, out var outside)) continue;
                    var link = new NavMeshLinkData
                    {
                        startPosition = outside - StagingOrigin,
                        endPosition = inside,
                        bidirectional = true,
                        width = 0f,
                        area = 0,
                        agentTypeID = exterior.agentTypeID,
                        costModifier = -1f,
                    };
                    links.Add(new BuildingLink(link, entrance.tripAnchor));
                }
                placement.endLink = links.Count;
                if (placement.firstLink != placement.endLink)
                {
                    placement.data = prototype.data;
                    report.buildingInstances++;
                }
            }
            finally { foreach (var instance in temporary) if (instance.valid) instance.Remove(); }
        }

        private static bool TryExterior(Placement placement, Vector3 threshold, Vector3 outward,
            float sideClearance, float insideLevel, NavMeshBuildSettings exterior, NavMeshQueryFilter filter,
            out Vector3 outside)
        {
            outside = default;
            var increment = Mathf.Clamp(exterior.voxelSize, .05f, .15f);
            var snapDistance = Mathf.Max(exterior.agentClimb, exterior.voxelSize * 2f) + Clearance;
            for (var distance = .35f; distance <= MaximumEntranceReach; distance += increment)
            {
                if (!TrySample(threshold + outward * distance, threshold, outward, sideClearance,
                        exterior.agentClimb, snapDistance, filter, out var candidate)) continue;
                if (Mathf.Abs(candidate.y - insideLevel) > exterior.agentClimb
                    || IsInsideFootprint(placement, candidate - StagingOrigin)) continue;
                outside = candidate;
                return true;
            }
            return false;
        }

        private static bool IsInsideFootprint(Placement placement, Vector3 point)
        {
            var local = Quaternion.Inverse(placement.rotation) * (point - placement.position) / placement.scale;
            var xz = new Vector2(local.x, local.z);
            foreach (var rect in placement.source.Footprint)
                if (rect.Contains(xz)) return true;
            return false;
        }

        private static bool TrySample(Vector3 query, Vector3 threshold, Vector3 direction,
            float sideClearance, float levelTolerance, float sampleRadius, NavMeshQueryFilter filter,
            out Vector3 position)
        {
            position = default;
            if (!NavMesh.SamplePosition(query, out var sample, sampleRadius, filter)) return false;
            var offset = sample.position - threshold;
            if (Mathf.Abs(offset.y) > levelTolerance) return false;
            offset.y = 0f;
            var depth = Vector3.Dot(offset, direction);
            if (depth < .25f || depth > MaximumEntranceReach
                || (offset - depth * direction).sqrMagnitude > sideClearance * sideClearance) return false;
            position = sample.position;
            return true;
        }

        internal void Register(Transform island)
        {
            if (registered || links.Count == 0) return;
            registered = true;
            foreach (var placement in placements)
            {
                if (placement.data == null || placement.instance.valid) continue;
                placement.registeredPosition = island.TransformPoint(placement.position);
                placement.registeredRotation = island.rotation * placement.rotation;
                placement.instance = NavMesh.AddNavMeshData(placement.data,
                    placement.registeredPosition, placement.registeredRotation);
            }
            foreach (var link in links)
                linkInstances.Add(NavMesh.AddLink(link.data, island.position, island.rotation));
        }

        internal void AddActivePoints(NavMeshQueryFilter filter, List<TownBuildingNavigationPoint> results)
        {
            if (!registered) return;
            foreach (var placement in placements)
                if (TryGetActivePoint(placement, filter, out var point)) results.Add(point);
        }

        internal bool TryGetActivePoint(Transform building, NavMeshQueryFilter filter,
            out TownBuildingNavigationPoint point)
        {
            point = default;
            if (!registered || building == null) return false;
            foreach (var placement in placements)
                if (placement.frame == building) return TryGetActivePoint(placement, filter, out point);
            return false;
        }

        private bool TryGetActivePoint(Placement placement, NavMeshQueryFilter filter,
            out TownBuildingNavigationPoint point)
        {
            point = default;
            var frame = placement.frame;
            if (frame == null || !frame.gameObject.activeInHierarchy || frame.parent != placement.settlement
                || !placement.instance.valid) return false;

            var end = Mathf.Min(placement.endLink, linkInstances.Count);
            for (var index = placement.firstLink; index < end; index++)
            {
                var anchor = links[index].tripAnchor;
                var link = linkInstances[index];
                if (!anchor.HasValue || !NavMesh.IsLinkValid(link) || !NavMesh.IsLinkActive(link)) continue;

                var expected = placement.registeredPosition + placement.registeredRotation * anchor.Value;
                var physical = frame.TransformPoint(anchor.Value / placement.scale);
                // Preserve the building-only sample and reject stale placement poses or a
                // moved/carved surface instead of snapping to another floor or the street.
                if ((expected - physical).sqrMagnitude > ActivePointTolerance * ActivePointTolerance
                    || !NavMesh.SamplePosition(expected, out _, ActivePointTolerance, filter)) continue;
                point = new TownBuildingNavigationPoint(frame, placement.settlement, expected, placement.key);
                return true;
            }
            return false;
        }

        internal void Unregister()
        {
            if (!registered) return;
            registered = false;
            foreach (var link in linkInstances) if (NavMesh.IsLinkValid(link)) NavMesh.RemoveLink(link);
            linkInstances.Clear();
            foreach (var placement in placements)
            {
                if (placement.instance.valid) placement.instance.Remove();
                placement.instance = default;
            }
        }

        internal void Dispose()
        {
            Unregister();
            foreach (var prototype in prototypes.Values) DestroyUnityObject(prototype.data);
            prototypes.Clear();
            placements.Clear();
            links.Clear();
            footprints.Clear();
        }
    }
}
