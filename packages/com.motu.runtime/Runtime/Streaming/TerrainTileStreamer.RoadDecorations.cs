using System;
using System.Collections.Generic;
using Motu.Towns;
using UnityEngine;

namespace Motu.Streaming
{
    public sealed partial class TerrainTileStreamer
    {
        private readonly struct RoadDecorationPlacement
        {
            internal readonly GameObject Prefab;
            internal readonly Vector3 Position, Scale;
            internal readonly Quaternion Rotation;

            internal RoadDecorationPlacement(TownRoadDecorationMarker marker, TownRoadDecorationVariant variant,
                Vector3 ground, float scale)
            {
                Prefab = variant.Prefab;
                var up = RoadDecorationUp(marker).normalized;
                Position = ground + up * (variant.GroundOffset * scale);
                Rotation = Quaternion.LookRotation(RoadDecorationForward(marker), up) * variant.RotationOffset;
                Scale = variant.LocalScale * scale;
            }
        }

        private Dictionary<Vector2Int, List<RoadDecorationPlacement>> roadDecorationsByTile;
        private TownDecorationPool roadDecorationPool;

        internal void InstallRoadDecorations(TownRoadDecorationMarker[] markers, TownRoadDecorationVariant[] variants)
        {
            if (markers == null || markers.Length == 0) return;
            var buckets = new Dictionary<Vector2Int, List<RoadDecorationPlacement>>();
            var ids = new HashSet<string>(StringComparer.Ordinal);
            var scale = worldSize / TownRenderer.NativeWorldSizeMetres;
            foreach (var marker in markers)
            {
                if (!ValidRoadDecoration(marker, variants) || !ids.Add(marker.id))
                    throw new InvalidOperationException($"Invalid roadside decoration marker '{marker?.id}'.");
                var ground = TownRenderer.Position(marker.position, TownRenderer.NativeWorldSizeMetres) * scale;
                var placement = new RoadDecorationPlacement(marker, variants[marker.prefab_index], ground, scale);
                var key = LocalCell(ground, Lod1Resolution);
                if (!buckets.TryGetValue(key, out var bucket))
                    buckets.Add(key, bucket = new List<RoadDecorationPlacement>());
                bucket.Add(placement);
            }
            roadDecorationsByTile = buckets;
        }

        private static bool ValidRoadDecoration(TownRoadDecorationMarker marker, TownRoadDecorationVariant[] variants)
        {
            if (string.IsNullOrEmpty(marker?.id) || marker.position?.Length != 3
                || marker.forward?.Length is not (2 or 3) || marker.up is { Length: > 0 and not 3 }
                || variants == null || (uint)marker.prefab_index >= (uint)variants.Length) return false;
            var position = marker.position;
            var up = RoadDecorationUp(marker);
            var rightLength = Vector3.Cross(RoadDecorationForward(marker), up).sqrMagnitude;
            return position[0] >= 0f && position[0] <= TownRenderer.NativeWorldSizeMetres
                && position[1] >= 0f && position[1] <= TownRenderer.NativeWorldSizeMetres && float.IsFinite(position[2])
                && up.y > 0f && float.IsFinite(rightLength) && rightLength > 0.000001f;
        }

        private static Vector3 RoadDecorationForward(TownRoadDecorationMarker marker) => marker.forward.Length == 3
            ? TownRenderer.Vector(marker.forward)
            : new Vector3(marker.forward[0], 0f, marker.forward[1]);

        private static Vector3 RoadDecorationUp(TownRoadDecorationMarker marker) => marker.up is { Length: 3 }
            ? TownRenderer.Vector(marker.up)
            : Vector3.up;

        private void ShowRoadDecorations(Vector2Int key, TileGroup owner, Tile tile)
        {
            if (roadDecorationsByTile == null || !roadDecorationsByTile.TryGetValue(key, out var bucket)) return;
            roadDecorationPool ??= TownDecorationPool.Acquire(gameObject.scene);
            owner.roadDecorations = new List<(GameObject, GameObject)>(bucket.Count);
            foreach (var placement in bucket)
            {
                if (placement.Prefab == null) continue;
                var instance = roadDecorationPool.Rent(placement.Prefab);
                owner.roadDecorations.Add((placement.Prefab, instance));
                instance.transform.SetParent(tile.gameObject.transform, false);
                instance.transform.SetLocalPositionAndRotation(placement.Position, placement.Rotation);
                instance.transform.localScale = placement.Scale;
                instance.SetActive(true);
            }
        }

        private void ReturnRoadDecorations(TileGroup group)
        {
            if (group.roadDecorations == null) return;
            foreach (var (prefab, instance) in group.roadDecorations)
                roadDecorationPool.Return(prefab, instance);
            group.roadDecorations = null;
        }

        private void ReleaseRoadDecorations()
        {
            roadDecorationsByTile = null;
            if (roadDecorationPool == null) return;
            foreach (var group in lod0Groups.Values) ReturnRoadDecorations(group);
            roadDecorationPool.Release();
            roadDecorationPool = null;
        }
    }
}
