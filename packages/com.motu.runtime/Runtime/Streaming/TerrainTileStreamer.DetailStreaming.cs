using System;
using System.Collections;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Threading;
using System.Threading.Tasks;
using UnityEngine;
using Unity.Profiling;
using UnityEngine.Rendering;
using Motu.Interop;
using Motu.Islands;
using Motu.World;

namespace Motu.Streaming
{
    public sealed partial class TerrainTileStreamer
    {
        private const int Lod1TilesPerRenderBatch = 8;

        private IEnumerator UpdateLod1NeighborhoodIncremental(Vector2Int center)
        {
            var replacements = new List<KeyValuePair<Vector2Int, TileGroup>>(9);
            var desired = NeighbourKeys(center, Lod2Resolution);
            try
            {
                foreach (var key in desired)
                {
                    // River and rock meshes were previously all uploaded in the
                    // activation frame after LOD 1 finished. Build their groups
                    // while the coarse tile is still covering this area.
                    yield return EnsureFeatureGroupIncremental(key, preparedRiverTiles,
                        riverRoot, riverMaterial, "River", riverGroups,
                        () => center == requestedLod2);
                    if (center != requestedLod2) yield break;
                    yield return EnsureFeatureGroupIncremental(key, preparedRiverRockTiles,
                        riverRockRoot, rockMaterial, "River rock", riverRockGroups,
                        () => center == requestedLod2);
                    if (center != requestedLod2) yield break;
                    var clampSides = ClampSidesFor(key, center, Lod2Resolution);
                    if (lod1Groups.TryGetValue(key, out var existing)
                        && existing.clampSides == clampSides)
                    {
                        continue;
                    }
                    TileGroup replacement = null;
                    yield return CreateGroupIncremental(1, key, Lod2Resolution, clampSides,
                        () => center == requestedLod2, value => replacement = value);
                    if (replacement == null) yield break;
                    replacement.root.SetActive(false);
                    pendingTransitionGroups.Add(replacement);
                    replacements.Add(
                        new KeyValuePair<Vector2Int, TileGroup>(key, replacement));
                    yield return null;
                    if (center != requestedLod2)
                    {
                        yield break;
                    }
                }

                var retired = new List<TileGroup>(lod1Groups.Count);
                foreach (var replacement in replacements)
                {
                    if (lod1Groups.TryGetValue(replacement.Key, out var existing))
                    {
                        // Destroy waits a frame. Hide first so the old mesh cannot draw over its replacement.
                        HideRetiredTerrain(existing);
                        lod1Groups.Remove(replacement.Key);
                        retired.Add(existing);
                    }
                    lod1Groups.Add(replacement.Key, replacement.Value);
                    pendingTransitionGroups.Remove(replacement.Value);
                    replacement.Value.root.SetActive(true);
                }

                var desiredSet = new HashSet<Vector2Int>(desired);
                removalScratch.Clear();
                foreach (var key in lod1Groups.Keys)
                {
                    if (!desiredSet.Contains(key))
                    {
                        removalScratch.Add(key);
                    }
                }
                foreach (var key in removalScratch)
                {
                    var group = lod1Groups[key];
                    HideRetiredTerrain(group);
                    retired.Add(group);
                    lod1Groups.Remove(key);
                    SetRiverGroupActive(key, false);
                    SetRiverRockGroupActive(key, false);
                    RevealLod2TileIfUncovered(key);
                }

                foreach (var key in desired)
                {
                    SetLod2TileActive(key, false);
                    SetRiverGroupActive(key, true);
                    SetRiverRockGroupActive(key, true);
                }
                RebuildTerrainBatchIfDirty(lod2Group);

                // LOD 1 is installed before LOD 0 catches up. A new group is born
                // with every tile visible, so hide any tile that still has detail.
                foreach (var key in lod0Groups.Keys)
                {
                    SetLod1TileActive(key, false);
                }
                RebuildDirtyLod1Batches();

                foreach (var group in retired)
                {
                    DestroyGroup(group);
                    yield return null;
                }
            }
            finally
            {
                foreach (var pending in replacements)
                {
                    if (!lod1Groups.TryGetValue(pending.Key, out var installed)
                        || !ReferenceEquals(installed, pending.Value))
                    {
                        pendingTransitionGroups.Remove(pending.Value);
                        DestroyGroup(pending.Value);
                    }
                    else
                    {
                        pendingTransitionGroups.Remove(pending.Value);
                    }
                }
            }
        }

        private IEnumerator UpdateLod0NeighborhoodIncremental(Vector2Int center)
        {
            var replacements = new List<KeyValuePair<Vector2Int, TileGroup>>(9);
            var desired = NeighbourKeys(center, Lod1Resolution);
            try
            {
                foreach (var key in desired)
                {
                    var clampSides = ClampSidesFor(key, center, Lod1Resolution);
                    if (lod0Groups.TryGetValue(key, out var existing)
                        && existing.clampSides == clampSides)
                    {
                        continue;
                    }
                    TileGroup replacement = null;
                    yield return CreateGroupIncremental(0, key, Lod1Resolution, clampSides,
                        () => center == requestedLod1, value => replacement = value);
                    if (replacement == null) yield break;
                    replacement.root.SetActive(false);
                    pendingTransitionGroups.Add(replacement);
                    replacements.Add(
                        new KeyValuePair<Vector2Int, TileGroup>(key, replacement));
                    yield return null;
                    if (center != requestedLod1)
                    {
                        yield break;
                    }
                }

                var retired = new List<TileGroup>(lod0Groups.Count);
                foreach (var replacement in replacements)
                {
                    var previous = PublishLod0Group(replacement.Key, replacement.Value);
                    if (previous != null) retired.Add(previous);
                }

                var desiredSet = new HashSet<Vector2Int>(desired);
                removalScratch.Clear();
                foreach (var key in lod0Groups.Keys)
                {
                    if (!desiredSet.Contains(key))
                    {
                        removalScratch.Add(key);
                    }
                }
                foreach (var key in removalScratch)
                {
                    var group = lod0Groups[key];
                    HideLod0Group(group);
                    retired.Add(group);
                    lod0Groups.Remove(key);
                    SetLod1TileActive(key, true);
                    HideWheatPlants(key);
                    RevealLod2TileIfUncovered(new Vector2Int(
                        key.x / Divisions,
                        key.y / Divisions));
                }
                foreach (var key in desired)
                {
                    SetLod1TileActive(key, false);
                }
                RebuildDirtyLod1Batches();
                RebuildTerrainBatchIfDirty(lod2Group);
                grassTilesDirty = true;

                foreach (var group in retired)
                {
                    DestroyGroup(group);
                    yield return null;
                }
            }
            finally
            {
                foreach (var pending in replacements)
                {
                    if (!lod0Groups.TryGetValue(pending.Key, out var installed)
                        || !ReferenceEquals(installed, pending.Value))
                    {
                        pendingTransitionGroups.Remove(pending.Value);
                        DestroyGroup(pending.Value);
                    }
                    else
                    {
                        pendingTransitionGroups.Remove(pending.Value);
                    }
                }
            }
        }

        internal TileGroup PublishLod0Group(Vector2Int key, TileGroup replacement)
        {
            if (lod0Groups.TryGetValue(key, out var previous))
                HideLod0Group(previous);
            lod0Groups[key] = replacement;
            pendingTransitionGroups.Remove(replacement);
            replacement.root.SetActive(true);
            var tile = replacement.tiles[0];
            if (tile != null) ShowRoadDecorations(key, replacement, tile);
            ShowWheatPlants(key, tile?.wheatPlants, previous == null);
            return previous;
        }

        private void HideLod0Group(TileGroup group)
        {
            ReturnRoadDecorations(group);
            HideRetiredTerrain(group);
        }

        private static void HideRetiredTerrain(TileGroup group)
        {
            if (group?.root != null)
            {
                group.root.SetActive(false);
            }
        }

        private bool Lod2CellContainsLod0(Vector2Int lod2Key)
        {
            var originX = lod2Key.x * Divisions;
            var originY = lod2Key.y * Divisions;
            var endX = originX + Divisions;
            var endY = originY + Divisions;
            foreach (var key in lod0Groups.Keys)
            {
                if (key.x >= originX && key.x < endX
                    && key.y >= originY && key.y < endY)
                {
                    return true;
                }
            }
            return false;
        }

        // LOD 2 is the fallback under a whole coarse cell. Leave it hidden while
        // any finer tile in that cell is still drawing.
        private void RevealLod2TileIfUncovered(Vector2Int lod2Key)
        {
            if (lod1Groups.ContainsKey(lod2Key) || Lod2CellContainsLod0(lod2Key))
            {
                return;
            }
            SetLod2TileActive(lod2Key, true);
        }

        private static List<Vector2Int> NeighbourKeys(Vector2Int center, int resolution)
        {
            var result = new List<Vector2Int>(9);
            ForEachNeighbour(center, resolution, result.Add);
            return result;
        }

        private void CollectOutsideNeighborhood(
            Dictionary<Vector2Int, TileGroup> groups,
            Vector2Int center,
            int resolution)
        {
            removalScratch.Clear();
            foreach (var key in groups.Keys)
            {
                if (key.x < 0
                    || key.y < 0
                    || key.x >= resolution
                    || key.y >= resolution
                    || Mathf.Abs(key.x - center.x) > NearbyRadius
                    || Mathf.Abs(key.y - center.y) > NearbyRadius)
                {
                    removalScratch.Add(key);
                }
            }
        }

        private static void ForEachNeighbour(Vector2Int center, int resolution, Action<Vector2Int> action)
        {
            var minimumX = Mathf.Max(center.x - NearbyRadius, 0);
            var maximumX = Mathf.Min(center.x + NearbyRadius, resolution - 1);
            var minimumY = Mathf.Max(center.y - NearbyRadius, 0);
            var maximumY = Mathf.Min(center.y + NearbyRadius, resolution - 1);
            for (var y = minimumY; y <= maximumY; y++)
            {
                for (var x = minimumX; x <= maximumX; x++)
                {
                    action(new Vector2Int(x, y));
                }
            }
        }

        internal static byte ClampSidesFor(Vector2Int key, Vector2Int center, int resolution)
        {
            var minimumX = Mathf.Max(center.x - NearbyRadius, 0);
            var maximumX = Mathf.Min(center.x + NearbyRadius, resolution - 1);
            var minimumY = Mathf.Max(center.y - NearbyRadius, 0);
            var maximumY = Mathf.Min(center.y + NearbyRadius, resolution - 1);
            byte sides = 0;
            if (key.y == maximumY && maximumY < resolution - 1)
            {
                sides |= ClampTop;
            }
            if (key.x == minimumX && minimumX > 0)
            {
                sides |= ClampLeft;
            }
            if (key.y == minimumY && minimumY > 0)
            {
                sides |= ClampBottom;
            }
            if (key.x == maximumX && maximumX < resolution - 1)
            {
                sides |= ClampRight;
            }
            return sides;
        }

        internal async Task<TileGroup> CreatePreparedGroupAsync(
            int lod,
            Vector2Int parent,
            IslandPreparedMesh[] preparedMeshes,
            CancellationToken cancellationToken,
            UnityFrameBudget installationBudget)
        {
            if (preparedMeshes == null || preparedMeshes.Length != Divisions * Divisions)
            {
                throw new InvalidOperationException("The prepared overview tile batch is invalid.");
            }

            GameObject root = null;
            var tiles = new Tile[preparedMeshes.Length];
            try
            {
                root = new GameObject($"LOD {lod} group {parent.x},{parent.y}");
                root.transform.SetParent(transform, false);
                for (var index = 0; index < preparedMeshes.Length; index++)
                {
                    cancellationToken.ThrowIfCancellationRequested();
                    var preparedMesh = preparedMeshes[index];
                    if (preparedMesh != null)
                    {
                        var mesh = IslandMeshInterop.CreateTerrainMesh(preparedMesh, lod);
                        var localX = index % Divisions;
                        var localY = index / Divisions;
                        var tileObject = new GameObject($"LOD {lod} tile {localX},{localY}");
                        tileObject.transform.SetParent(root.transform, false);
                        tileObject.AddComponent<MeshFilter>().sharedMesh = mesh;
                        tiles[index] = new Tile(tileObject, mesh);
                        InstallWheatTile(tiles[index], preparedMesh.wheat, lod);
                    }

                    // Mesh and tangent uploads must use Unity's main thread. Yield
                    // according to elapsed upload time rather than a fixed mesh count,
                    // because generated tile complexity varies considerably.
                    await installationBudget.YieldIfExceededAsync(cancellationToken);
                }
                var group = new TileGroup(root, tiles, 0);
                ConfigureTerrainBatch(group, lod);
                return group;
            }
            catch
            {
                DestroyGroup(new TileGroup(root, tiles, 0));
                throw;
            }
        }

        private IEnumerator CreateGroupIncremental(
            int lod, Vector2Int parent, int parentResolution, byte clampSides,
            Func<bool> isCurrent, Action<TileGroup> accept)
        {
            using var cancellation = CancellationTokenSource.CreateLinkedTokenSource(transitionCancellation.Token);
            var divisions = lod == 0 ? Lod0Divisions : Divisions;
            var inverse = 1f / parentResolution;
            var area = new MotuNative.ExportArea(parent.x * inverse, parent.y * inverse,
                (parent.x + 1) * inverse, (parent.y + 1) * inverse);
            var preparation = TerrainGridWorker.PrepareAsync(nativeOwner, area, lod, divisions,
                clampSides, worldSize, cancellation.Token, wheatFields);
            // Observe faults even if a teleport/unload abandons this coroutine.
            _ = preparation.ContinueWith(task => { _ = task.Exception; },
                CancellationToken.None, TaskContinuationOptions.OnlyOnFaulted | TaskContinuationOptions.ExecuteSynchronously,
                TaskScheduler.Default);
            TileGroup group = null;
            var accepted = false;
            try
            {
                while (!preparation.IsCompleted)
                {
                    if (!isCurrent()) yield break;
                    yield return null;
                }
                if (!isCurrent() || cancellation.IsCancellationRequested) yield break;
                var meshes = preparation.GetAwaiter().GetResult();
                var root = new GameObject($"LOD {lod} group {parent.x},{parent.y}");
                root.SetActive(false);
                root.transform.SetParent(transform, false);
                group = new TileGroup(root, new Tile[meshes.Length], clampSides);
                pendingTransitionGroups.Add(group);
                var timer = System.Diagnostics.Stopwatch.StartNew();
                var marker = lod == 0 ? Lod0TransitionMarker : Lod1TransitionMarker;
                for (var index = 0; index < meshes.Length; index++)
                {
                    if (!isCurrent() || cancellation.IsCancellationRequested) yield break;
                    if (meshes[index] != null)
                    using (marker.Auto())
                    {
                        var mesh = IslandMeshInterop.CreateTerrainMesh(meshes[index], lod);
                        var tile = new GameObject($"LOD {lod} tile {parent.x * divisions + index % divisions},{parent.y * divisions + index / divisions}");
                        tile.transform.SetParent(root.transform, false);
                        tile.AddComponent<MeshFilter>().sharedMesh = mesh;
                        group.tiles[index] = new Tile(tile, mesh);
                        if (lod == 0) ConfigureTerrainRenderer(tile);
                        InstallWheatTile(group.tiles[index], meshes[index].wheat, lod);
                        meshes[index] = null;
                    }
                    if (timer.Elapsed.TotalMilliseconds >= uploadBudgetMilliseconds)
                    {
                        yield return null;
                        timer.Restart();
                    }
                }
                if (!isCurrent() || cancellation.IsCancellationRequested) yield break;
                if (lod == 1)
                {
                    yield return ConfigureTerrainBatchesIncremental(group, lod, isCurrent, marker);
                    if (!isCurrent() || cancellation.IsCancellationRequested) yield break;
                }
                using (marker.Auto())
                {
                    ConfigureBoulderColliders(group, lod, parent);
                }
                accept(group);
                accepted = true;
            }
            finally
            {
                cancellation.Cancel();
                if (!accepted && group != null && pendingTransitionGroups.Remove(group)) DestroyGroup(group);
            }
        }

        private static MeshRenderer AddShadowedRenderer(GameObject target, Material material)
        {
            var renderer = target.AddComponent<MeshRenderer>();
            renderer.sharedMaterial = material;
            renderer.shadowCastingMode = ShadowCastingMode.On;
            renderer.receiveShadows = true;
            return renderer;
        }

        private void ConfigureTerrainRenderer(GameObject tileObject)
        {
            var renderer = AddShadowedRenderer(tileObject, terrainMaterial);
            renderer.SetPropertyBlock(lod0MaterialProperties);
        }

        internal void ConfigureTerrainBatch(TileGroup group, int lod)
        {
            if (group == null || lod == 0) return;
            var batchSize = lod == 1 ? Lod1TilesPerRenderBatch : group.tiles.Length;
            for (var first = 0; first < group.tiles.Length; first += batchSize)
                ConfigureTerrainBatchRange(group, lod, first,
                    Mathf.Min(first + batchSize, group.tiles.Length));
        }

        private IEnumerator ConfigureTerrainBatchesIncremental(TileGroup group, int lod,
            Func<bool> isCurrent, ProfilerMarker marker)
        {
            for (var first = 0; first < group.tiles.Length; first += Lod1TilesPerRenderBatch)
            {
                if (!isCurrent()) yield break;
                using (marker.Auto())
                    ConfigureTerrainBatchRange(group, lod, first,
                        Mathf.Min(first + Lod1TilesPerRenderBatch, group.tiles.Length));
                yield return null;
            }
        }

        private void ConfigureTerrainBatchRange(TileGroup group, int lod, int first, int last)
        {
            var instances = new List<CombineInstance>(last - first);
            var totalVertexCount = 0;
            var totalIndexCount = 0;
            for (var index = first; index < last; index++)
            {
                var tile = group.tiles[index];
                if (tile == null)
                {
                    continue;
                }
                totalIndexCount = checked(totalIndexCount + (int)tile.mesh.GetIndexCount(0));
                instances.Add(new CombineInstance
                {
                    mesh = tile.mesh,
                    subMeshIndex = 0,
                    transform = Matrix4x4.identity,
                });
                totalVertexCount = checked(totalVertexCount + tile.mesh.vertexCount);
            }

            if (instances.Count == 0)
            {
                return;
            }

            GameObject batchObject = null;
            Mesh batchMesh = null;
            try
            {
                batchMesh = new Mesh
                {
                    name = $"Terrain LOD {lod} combined batch {group.renderBatches.Count}",
                    indexFormat = totalVertexCount > ushort.MaxValue
                        ? IndexFormat.UInt32
                        : IndexFormat.UInt16,
                };
                // Unity can omit unused source vertices when combining. Preserve a
                // submesh per tile long enough to capture Unity's actual index remapping.
                batchMesh.CombineMeshes(instances.ToArray(), false, false, false);
                var subMesh = 0;
                for (var index = first; index < last; index++)
                {
                    var tile = group.tiles[index];
                    if (tile != null)
                        tile.batchIndices = batchMesh.GetIndices(subMesh++);
                }
                batchMesh.subMeshCount = 1;

                batchObject = new GameObject(batchMesh.name);
                batchObject.layer = group.root.layer;
                batchObject.transform.SetParent(group.root.transform, false);
                batchObject.AddComponent<MeshFilter>().sharedMesh = batchMesh;
                AddShadowedRenderer(batchObject, lod == 1
                    ? terrainLod1Material
                    : terrainLod2Material);

                var batch = new RenderBatch(batchObject, batchMesh, first, last, totalIndexCount);
                RebuildRenderBatch(group, batch);
                batchMesh.UploadMeshData(false);
                var batchIndex = group.renderBatches.Count;
                group.renderBatches.Add(batch);
                for (var index = first; index < last; index++)
                    if (group.tiles[index] != null) group.tiles[index].renderBatchIndex = batchIndex;
                if (group.batchMesh == null)
                {
                    group.batchObject = batchObject;
                    group.batchMesh = batchMesh;
                }
            }
            catch
            {
                DestroyUnityObject(batchObject);
                DestroyUnityObject(batchMesh);
                throw;
            }
        }

        internal static void SetBatchedTileActive(
            TileGroup group,
            int tileIndex,
            bool active)
        {
            if (group == null
                || tileIndex < 0
                || tileIndex >= group.tiles.Length)
            {
                return;
            }
            var tile = group.tiles[tileIndex];
            if (tile == null || tile.gameObject.activeSelf == active)
            {
                return;
            }
            tile.gameObject.SetActive(active);
            if (tile.renderBatchIndex >= 0)
                group.renderBatches[tile.renderBatchIndex].dirty = true;
        }

        internal static void RebuildTerrainBatchIfDirty(TileGroup group)
        {
            if (group == null) return;
            foreach (var batch in group.renderBatches)
                if (batch.dirty) RebuildRenderBatch(group, batch);
        }

        private static void RebuildRenderBatch(TileGroup group, RenderBatch batch)
        {
            batch.activeIndices.Clear();
            for (var index = batch.firstTile; index < batch.lastTile; index++)
            {
                var tile = group.tiles[index];
                if (tile?.batchIndices != null && tile.gameObject.activeSelf)
                {
                    batch.activeIndices.AddRange(tile.batchIndices);
                }
            }
            batch.mesh.SetIndices(
                batch.activeIndices,
                MeshTopology.Triangles,
                0,
                false);
            batch.gameObject.SetActive(batch.activeIndices.Count != 0);
            batch.dirty = false;
        }

        private void RebuildDirtyLod1Batches()
        {
            foreach (var group in lod1Groups.Values)
            {
                RebuildTerrainBatchIfDirty(group);
            }
        }

        internal static Mesh CreateEdgeMesh(Mesh source)
        {
            var triangles = source.GetIndices(0);
            var uniqueEdges = new HashSet<ulong>(triangles.Length);
            var lineIndices = new List<int>(triangles.Length);
            for (var index = 0; index + 2 < triangles.Length; index += 3)
            {
                AddUniqueEdge(
                    uniqueEdges,
                    lineIndices,
                    triangles[index],
                    triangles[index + 1]);
                AddUniqueEdge(
                    uniqueEdges,
                    lineIndices,
                    triangles[index + 1],
                    triangles[index + 2]);
                AddUniqueEdge(
                    uniqueEdges,
                    lineIndices,
                    triangles[index + 2],
                    triangles[index]);
            }

            var edgeMesh = new Mesh
            {
                name = $"{source.name} Edges",
                indexFormat = source.indexFormat,
                vertices = source.vertices,
                bounds = source.bounds,
            };
            edgeMesh.SetIndices(lineIndices, MeshTopology.Lines, 0, false);
            edgeMesh.UploadMeshData(true);
            return edgeMesh;
        }

        private static void AddUniqueEdge(
            HashSet<ulong> uniqueEdges,
            List<int> lineIndices,
            int first,
            int second)
        {
            if (first == second)
            {
                return;
            }
            var minimum = Mathf.Min(first, second);
            var maximum = Mathf.Max(first, second);
            var key = ((ulong)(uint)minimum << 32) | (uint)maximum;
            if (!uniqueEdges.Add(key))
            {
                return;
            }
            lineIndices.Add(minimum);
            lineIndices.Add(maximum);
        }

        private void UpdateGrassTiles(Vector3 playerPosition)
        {
            var movement = playerPosition - lastGrassPosition;
            movement.y = 0f;
            if (!grassTilesDirty
                && movement.sqrMagnitude
                    < GrassPositionUpdateDistance * GrassPositionUpdateDistance)
            {
                return;
            }

            foreach (var group in lod0Groups.Values)
            {
                foreach (var tile in group.tiles)
                {
                    if (tile != null)
                    {
                        SetGrassActive(tile, IntersectsGrassRadius(tile.mesh.bounds, playerPosition));
                    }
                }
            }
            lastGrassPosition = playerPosition;
            grassTilesDirty = false;
        }

        private bool IntersectsGrassRadius(Bounds bounds, Vector3 playerPosition)
        {
            var xDistance = Mathf.Max(
                Mathf.Abs(playerPosition.x - bounds.center.x) - bounds.extents.x,
                0f);
            var zDistance = Mathf.Max(
                Mathf.Abs(playerPosition.z - bounds.center.z) - bounds.extents.z,
                0f);
            return xDistance * xDistance + zDistance * zDistance
                <= grassBoundsRadius * grassBoundsRadius;
        }

        internal void SetGrassActive(Tile tile, bool active)
        {
            if (!active)
            {
                tile.grassObject?.SetActive(false);
                return;
            }
            if (tile.grassObject == null)
            {
                tile.grassObject = new GameObject("Grass shells");
                tile.grassObject.transform.SetParent(tile.gameObject.transform, false);
                tile.grassObject.AddComponent<MeshFilter>().sharedMesh = tile.mesh;
                var renderer = tile.grassObject.AddComponent<MeshRenderer>();
                renderer.sharedMaterial = grassMaterial;
                renderer.shadowCastingMode = UnityEngine.Rendering.ShadowCastingMode.Off;
                renderer.receiveShadows = true;
            }
            tile.grassObject.SetActive(true);
        }

        internal static void SetAllGrassInactive(TileGroup group)
        {
            if (group == null)
            {
                return;
            }
            foreach (var tile in group.tiles)
            {
                tile?.grassObject?.SetActive(false);
            }
        }

        internal TileGroup CreateRiverGroup(Vector2Int parent)
        {
            return CreatePreparedFeatureGroup(
                parent,
                preparedRiverTiles,
                riverRoot,
                riverMaterial,
                "River",
                trackLakes: true);
        }

        internal TileGroup CreateRiverRockGroup(Vector2Int parent)
        {
            return CreatePreparedFeatureGroup(
                parent,
                preparedRiverRockTiles,
                riverRockRoot,
                rockMaterial,
                "River rock");
        }

        internal static TileGroup CreatePreparedFeatureGroup(
            Vector2Int parent,
            IslandPreparedMesh[] preparedTiles,
            GameObject featureRoot,
            Material material,
            string label,
            bool trackLakes = false)
        {
            GameObject root = null;
            var tiles = new Tile[Divisions * Divisions];
            try
            {
                root = new GameObject($"{label} group {parent.x},{parent.y}");
                root.layer = featureRoot.layer;
                root.transform.SetParent(featureRoot.transform, false);
                for (var localY = 0; localY < Divisions; localY++)
                {
                    for (var localX = 0; localX < Divisions; localX++)
                    {
                        var globalX = parent.x * Divisions + localX;
                        var globalY = parent.y * Divisions + localY;
                        var preparedIndex = globalY * Lod1Resolution + globalX;
                        var preparedMesh = preparedTiles[preparedIndex];
                        if (preparedMesh == null)
                        {
                            continue;
                        }

                        var tileIndex = localY * Divisions + localX;
                        tiles[tileIndex] = CreatePreparedFeatureTile(root, material, label,
                            globalX, globalY, preparedMesh, trackLakes);
                        preparedTiles[preparedIndex] = null;
                    }
                }
                return new TileGroup(root, tiles, 0);
            }
            catch
            {
                DestroyGroup(new TileGroup(root, tiles, 0));
                throw;
            }
        }

        private IEnumerator EnsureFeatureGroupIncremental(Vector2Int parent,
            IslandPreparedMesh[] preparedTiles, GameObject featureRoot,
            Material material, string label,
            Dictionary<Vector2Int, TileGroup> groups, Func<bool> stillWanted)
        {
            if (groups.ContainsKey(parent)) yield break;
            TileGroup group = null;
            try
            {
                var root = new GameObject($"{label} group {parent.x},{parent.y}");
                root.SetActive(false);
                root.layer = featureRoot.layer;
                root.transform.SetParent(featureRoot.transform, false);
                group = new TileGroup(root, new Tile[Divisions * Divisions], 0);
                var timer = System.Diagnostics.Stopwatch.StartNew();
                for (var localY = 0; localY < Divisions; localY++)
                for (var localX = 0; localX < Divisions; localX++)
                {
                    if (!stillWanted()) yield break;
                    var globalX = parent.x * Divisions + localX;
                    var globalY = parent.y * Divisions + localY;
                    var preparedIndex = globalY * Lod1Resolution + globalX;
                    var prepared = preparedTiles[preparedIndex];
                    if (prepared != null)
                    {
                        group.tiles[localY * Divisions + localX] = CreatePreparedFeatureTile(root,
                            material, label, globalX, globalY, prepared, featureRoot == riverRoot);
                    }
                    if (timer.Elapsed.TotalMilliseconds >= uploadBudgetMilliseconds)
                    {
                        yield return null;
                        timer.Restart();
                    }
                }
                if (!stillWanted()) yield break;
                // Keep prepared data intact until the whole group is installed;
                // cancelled transitions can then safely retry this region.
                for (var localY = 0; localY < Divisions; localY++)
                for (var localX = 0; localX < Divisions; localX++)
                    preparedTiles[(parent.y * Divisions + localY) * Lod1Resolution
                        + parent.x * Divisions + localX] = null;
                groups.Add(parent, group);
                group = null;
            }
            finally
            {
                if (group != null) DestroyGroup(group);
            }
        }

        private async Task<TileGroup> CreateLakeOverviewAsync(
            CancellationToken cancellationToken, UnityFrameBudget installationBudget)
        {
            var root = new GameObject("Lake LOD 2 group");
            root.layer = riverRoot.layer;
            root.transform.SetParent(riverRoot.transform, false);
            var group = new TileGroup(root, new Tile[Lod2Resolution * Lod2Resolution], 0);
            try
            {
                for (var y = 0; y < Lod2Resolution; y++)
                for (var x = 0; x < Lod2Resolution; x++)
                {
                    cancellationToken.ThrowIfCancellationRequested();
                    var lake = BuildLakeOverviewMesh(preparedRiverTiles, new Vector2Int(x, y));
                    if (lake != null)
                    {
                        group.tiles[y * Lod2Resolution + x] = CreatePreparedFeatureTile(
                            root, riverMaterial, "Lake", x, y, lake, trackLakes: false, lod: 2);
                    }
                    await installationBudget.YieldIfExceededAsync(cancellationToken);
                }
                return group;
            }
            catch
            {
                DestroyGroup(group);
                throw;
            }
        }

        internal static IslandPreparedMesh BuildLakeOverviewMesh(
            IslandPreparedMesh[] riverTiles, Vector2Int cell)
        {
            // Combine only the standing-water faces into one mesh per coarse cell.
            var vertices = new List<Vector3>();
            var normals = new List<Vector3>();
            var uv = new List<Vector2>();
            var triangles = new List<int>();
            var remapped = new Dictionary<int, int>();
            for (var y = cell.y * Divisions; y < (cell.y + 1) * Divisions; y++)
            for (var x = cell.x * Divisions; x < (cell.x + 1) * Divisions; x++)
            {
                var source = riverTiles[y * Lod1Resolution + x];
                if (source == null) continue;
                remapped.Clear();
                for (var i = 0; i < source.triangles.Length; i += 3)
                {
                    var a = source.triangles[i];
                    var b = source.triangles[i + 1];
                    var c = source.triangles[i + 2];
                    if (!IsStandingWaterTriangle(source.uv, a, b, c)) continue;
                    for (var corner = i; corner < i + 3; corner++)
                    {
                        var vertex = source.triangles[corner];
                        if (!remapped.TryGetValue(vertex, out var mapped))
                        {
                            mapped = vertices.Count;
                            remapped.Add(vertex, mapped);
                            vertices.Add(source.vertices[vertex]);
                            normals.Add(source.normals[vertex]);
                            uv.Add(source.uv[vertex]);
                        }
                        triangles.Add(mapped);
                    }
                }
            }
            return triangles.Count == 0 ? null : new IslandPreparedMesh(
                vertices.ToArray(), normals.ToArray(), triangles.ToArray(), uv.ToArray(),
                Array.Empty<Color>(), Array.Empty<Vector2>());
        }

        private static Tile CreatePreparedFeatureTile(GameObject root, Material material,
            string label, int x, int y, IslandPreparedMesh prepared, bool trackLakes, int lod = 1)
        {
            var mesh = IslandMeshInterop.CreateRiverMesh(prepared);
            var tileObject = new GameObject($"{label} LOD {lod} tile {x},{y}");
            tileObject.layer = root.layer;
            tileObject.transform.SetParent(root.transform, false);
            tileObject.AddComponent<MeshFilter>().sharedMesh = mesh;
            var renderer = AddShadowedRenderer(tileObject, material);
            return new Tile(tileObject, mesh)
            {
                reflectionLake = trackLakes ? ReflectionLakeTile.Create(prepared, renderer) : null,
            };
        }

        private void SetRiverGroupActive(Vector2Int key, bool active)
        {
            if (!riverGroups.TryGetValue(key, out var group))
            {
                if (!active) return;
                throw new InvalidOperationException($"River group {key} was not prepared.");
            }
            // The near river mesh already includes the lake. Swap coverage
            // with it so two copies of the same surface never draw together.
            group.root?.SetActive(active);
            lakeOverviewGroup?.tiles[key.y * Lod2Resolution + key.x]?.gameObject.SetActive(!active);
        }

        private void SetRiverRockGroupActive(Vector2Int key, bool active)
        {
            if (!riverRockGroups.TryGetValue(key, out var group))
            {
                if (!active) return;
                throw new InvalidOperationException($"River rock group {key} was not prepared.");
            }
            group.root?.SetActive(active);
        }

    }
}
