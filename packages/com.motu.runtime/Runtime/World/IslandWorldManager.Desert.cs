using System;
using System.Collections.Generic;
using System.Threading.Tasks;
using Motu.Islands;
using Motu.Rendering;
using UnityEngine;
using static Motu.Rendering.UnityObjectLifetime;

namespace Motu.World
{
    public sealed partial class IslandWorldManager
    {
        // A tile carries a complete 129 x 129 surface. Separate the mesh and
        // collider budgets from the much heavier detailed island pipeline.
        internal const int DesertSectionLimit = 48;
        private const float DesertVisualRadiusMetres = 6000f;
        private const float DesertCollisionRadiusMetres = 500f;

        private sealed class DesertRuntimeEntry
        {
            internal readonly DesertSectionRequest Request;
            internal DesertTerrainTile Tile;
            internal bool HasCollision;
            internal float RetryAfterTime;

            internal DesertRuntimeEntry(DesertSectionRequest request) => Request = request;
        }

        private readonly struct DesertCandidate
        {
            internal readonly DesertSectionRequest Request;
            internal readonly bool Current, Near;
            internal readonly float Priority;

            internal DesertCandidate(DesertSectionRequest request, bool current, float distance, float priority)
            {
                Request = request;
                Current = current;
                Near = distance <= DesertCollisionRadiusMetres;
                Priority = priority;
            }
        }

        private readonly struct DesertPreparation
        {
            internal readonly IslandPreparedMesh Mesh;
            internal readonly Exception Error;

            internal DesertPreparation(DesertSectionRequest request)
            {
                try
                {
                    Mesh = DesertTerrainTile.Prepare(request.Seed, request.SectionIndex,
                        request.SectionCount, request.InlandRow, IslandSizeMetres, request.MaximumHeightMetres);
                    Error = null;
                }
                catch (Exception error)
                {
                    Mesh = null;
                    Error = error;
                }
            }
        }

        private readonly Dictionary<WorldSectionCell, DesertRuntimeEntry> desertSections =
            new Dictionary<WorldSectionCell, DesertRuntimeEntry>();
        private readonly HashSet<WorldSectionCell> desertScanCells = new HashSet<WorldSectionCell>();
        private readonly List<DesertCandidate> desertCandidates = new List<DesertCandidate>();
        private readonly List<WorldSectionCell> desertRemovalCells = new List<WorldSectionCell>();
        private CoherentIslandFactory desertFactory;
        private WorldSectionCell lastDesertCell, lastDesertProjectedCell;
        private float nextDesertDiscoveryTime;
        private DesertRuntimeEntry preparingDesert;
        private Task<DesertPreparation> desertPreparation;
        private DesertTerrainMaterial northernDesertMaterial, southernDesertMaterial;

        internal int LoadedDesertSectionCount
        {
            get
            {
                var count = 0;
                foreach (var entry in desertSections.Values)
                    if (entry.Tile != null) count++;
                return count;
            }
        }

        internal int DesertColliderCount
        {
            get
            {
                var count = 0;
                foreach (var entry in desertSections.Values)
                    if (entry.Tile != null && entry.Tile.HasActiveCollider) count++;
                return count;
            }
        }

        private bool IsDesertCell(WorldSectionCell cell) =>
            IslandGenerationRequestFactory is CoherentIslandFactory factory && factory.IsDesertCell(cell.Z);

        private bool TryGetDesertCell(Vector3 position, out WorldSectionCell cell) =>
            WorldSectionCell.TryFromWorldPosition(position, out cell) && IsDesertCell(cell);

        /// <summary>Whether this position is in the inland desert, regardless of tile residency.</summary>
        public bool IsDesertAt(Vector3 position)
        {
            if (IslandGenerationRequestFactory is not CoherentIslandFactory factory
                || !float.IsFinite(position.x) || !float.IsFinite(position.z))
                return false;
            var size = (double)IslandSizeMetres;
            return position.z < (factory.BottomCoastRow - .5d) * size
                || position.z >= (factory.TopCoastRow + .5d) * size;
        }

        private DesertTerrainTile GetDesertTile(WorldSectionCell cell) =>
            desertSections.TryGetValue(cell, out var entry) ? entry.Tile : null;

        private bool TryGetDesertHeight(Vector3 position, out float height)
        {
            height = default;
            if (IslandGenerationRequestFactory is not CoherentIslandFactory factory
                || !WorldSectionCell.TryFromWorldPosition(position, out var cell)
                || !factory.TryCreateDesertSection(cell.X, cell.Z, out var request)) return false;
            var tile = GetDesertTile(cell);
            if (tile != null && tile.TryGetGroundHeight(position, out height)) return true;

            // Before publication, a fly-by still follows the same terrain triangles.
            // Subtract logical centres before converting to a local float.
            var direction = request.InlandSouth ? -1d : 1d;
            var local = new Vector3((float)((position.x - cell.CentreX) * direction), 0f,
                (float)((position.z - cell.CentreZ) * direction));
            if (!DesertTerrainTile.TrySampleProceduralGround(request.Seed, request.SectionIndex,
                request.SectionCount, request.InlandRow, IslandSizeMetres, request.MaximumHeightMetres,
                local, out var localHeight)) return false;
            height = SeaLevelWorldY() + localHeight;
            return true;
        }

        internal void UpdateDesertStreaming()
        {
            if (destroyed || !hasQueryPosition) return;
            if (desertFactory != IslandGenerationRequestFactory as CoherentIslandFactory)
            {
                ClearDesertSections();
                desertFactory = IslandGenerationRequestFactory as CoherentIslandFactory;
            }
            if (desertFactory != null)
                DiscoverDesertSections();
            PublishPreparedDesert();
            if (desertFactory == null) return;
            UpdateDesertResidency(lastQueryPosition);
            PrepareNextDesertSection();
        }

        private void DiscoverDesertSections()
        {
            if (!WorldSectionCell.TryFromWorldPosition(lastQueryPosition, out var current)
                || !WorldSectionCell.TryFromWorldPosition(projectedGenerationPosition, out var projected))
            {
                ClearDesertSections();
                return;
            }
            if (nextDesertDiscoveryTime > Time.unscaledTime && lastDesertCell.Equals(current)
                && lastDesertProjectedCell.Equals(projected)) return;
            lastDesertCell = current;
            lastDesertProjectedCell = projected;
            nextDesertDiscoveryTime = Time.unscaledTime + discoveryRefreshSeconds;
            var radius = Mathf.Min(DesertVisualRadiusMetres, EffectiveGenerationRadius);
            desertCandidates.Clear();
            desertScanCells.Clear();
            ScanDesertSections(current, lastQueryPosition, radius);
            ScanDesertSections(projected, projectedGenerationPosition, radius);
            desertCandidates.Sort(CompareDesertPriority);
            ReconcileDesertSections();
        }

        private void ScanDesertSections(WorldSectionCell centre, Vector3 position, float radius)
        {
            var cellRadius = Mathf.CeilToInt(radius / IslandSizeMetres) + 1;
            if ((centre.Z >= (long)desertFactory.BottomCoastRow + cellRadius)
                && (centre.Z <= (long)desertFactory.TopCoastRow - cellRadius)) return;
            for (var z = -cellRadius; z <= cellRadius; z++)
            for (var x = -cellRadius; x <= cellRadius; x++)
            {
                if (!centre.TryOffset(x, z, out var cell) || !desertFactory.IsDesertCell(cell.Z)
                    || cell.DistanceFromSection(position) > radius || desertScanCells.Contains(cell)
                    || !desertFactory.TryCreateDesertSection(cell.X, cell.Z, out var request)) continue;
                var coast = new WorldSectionCell(cell.X, request.CoastRow);
                if (CoastSubmersion(coast, request.InlandSouth, position) >= 1f) continue;
                desertScanCells.Add(cell);
                var distance = cell.DistanceFromSection(lastQueryPosition);
                var priority = Mathf.Min(distance,
                    cell.DistanceFromSection(projectedGenerationPosition) * forwardPriorityMultiplier);
                desertCandidates.Add(new DesertCandidate(request, cell.Equals(lastDesertCell), distance, priority));
            }
        }

        private void ReconcileDesertSections()
        {
            desertScanCells.Clear();
            var limit = Math.Min(DesertSectionLimit, desertCandidates.Count);
            for (var i = 0; i < limit; i++) desertScanCells.Add(desertCandidates[i].Request.Cell);
            desertRemovalCells.Clear();
            var retentionRadius = Mathf.Min(EffectiveUnloadRadius(), DesertVisualRadiusMetres + IslandSizeMetres);
            foreach (var pair in desertSections)
            {
                if (desertScanCells.Contains(pair.Key)) continue;
                // Use any free slots to retain installed tiles across small reversals.
                if (desertScanCells.Count < DesertSectionLimit && pair.Value.Tile != null
                    && (pair.Key.DistanceFromSection(lastQueryPosition) <= retentionRadius
                        || pair.Key.DistanceFromSection(projectedGenerationPosition) <= retentionRadius))
                    desertScanCells.Add(pair.Key);
                else
                    desertRemovalCells.Add(pair.Key);
            }
            foreach (var cell in desertRemovalCells)
            {
                DestroyDesertTile(desertSections[cell]);
                desertSections.Remove(cell);
            }
            for (var i = 0; i < limit; i++)
            {
                var request = desertCandidates[i].Request;
                if (!desertSections.ContainsKey(request.Cell))
                    desertSections.Add(request.Cell, new DesertRuntimeEntry(request));
            }
        }

        private static int CompareDesertPriority(DesertCandidate first, DesertCandidate second)
        {
            var order = second.Current.CompareTo(first.Current);
            if (order != 0) return order;
            order = second.Near.CompareTo(first.Near);
            if (order != 0) return order;
            order = first.Priority.CompareTo(second.Priority);
            if (order != 0) return order;
            order = first.Request.Cell.Z.CompareTo(second.Request.Cell.Z);
            return order != 0 ? order : first.Request.Cell.X.CompareTo(second.Request.Cell.X);
        }

        private void PrepareNextDesertSection()
        {
            if (desertPreparation != null) return;
            foreach (var candidate in desertCandidates)
            {
                if (!desertSections.TryGetValue(candidate.Request.Cell, out var entry)
                    || entry.Tile != null || Time.unscaledTime < entry.RetryAfterTime) continue;
                preparingDesert = entry;
                var request = entry.Request;
                desertPreparation = Task.Run(() => new DesertPreparation(request));
                return;
            }
        }

        private void PublishPreparedDesert()
        {
            if (desertPreparation == null || !desertPreparation.IsCompleted) return;
            var prepared = desertPreparation.GetAwaiter().GetResult();
            var entry = preparingDesert;
            desertPreparation = null;
            preparingDesert = null;
            if (!desertSections.TryGetValue(entry.Request.Cell, out var current) || current != entry) return;
            try
            {
                if (prepared.Error != null) throw prepared.Error;
                InstallDesertSection(entry, prepared.Mesh);
            }
            catch (Exception error)
            {
                Debug.LogException(error);
                entry.RetryAfterTime = Time.unscaledTime + failedGenerationRetrySeconds;
            }
        }

        private void InstallDesertSection(DesertRuntimeEntry entry, IslandPreparedMesh prepared)
        {
            var request = entry.Request;
            var root = new GameObject($"Desert {request.Cell.X},{request.Cell.Z}");
            root.transform.SetParent(transform, false);
            root.transform.SetPositionAndRotation(request.Cell.SceneCentre(SeaLevelWorldY()), request.WorldRotation);
            try
            {
                var tile = root.AddComponent<DesertTerrainTile>();
                tile.Install(prepared, GetDesertMaterial(request.InlandSouth), request.FieldOffset);
                entry.Tile = tile;
            }
            catch
            {
                root.SetActive(false);
                DestroyUnityObject(root);
                throw;
            }
        }

        private Material GetDesertMaterial(bool inlandSouth)
        {
            ref var instance = ref (inlandSouth ? ref southernDesertMaterial : ref northernDesertMaterial);
            instance ??= new DesertTerrainMaterial(desertFactory.CreateDesertMaterialColours(inlandSouth),
                desertFactory.DesertRenderingSettings, worldEnvironment?.WeatherNoiseTexture);
            return instance.Material;
        }

        private void UpdateDesertResidency(Vector3 position)
        {
            foreach (var entry in desertSections.Values)
            {
                if (entry.Tile == null) continue;
                var request = entry.Request;
                var collision = request.Cell.DistanceFromSection(position) <= DesertCollisionRadiusMetres;
                if (collision != entry.HasCollision)
                {
                    entry.Tile.SetCollisionEnabled(collision);
                    entry.HasCollision = collision;
                }
                var coast = new WorldSectionCell(request.Cell.X, request.CoastRow);
                var submersion = CoastSubmersion(coast, request.InlandSouth, position);
                entry.Tile.SetHorizonOffset(request.CoastSinkDepth * submersion, submersion < 1f);
            }
        }

        private void ClearDesertSections()
        {
            foreach (var entry in desertSections.Values) DestroyDesertTile(entry);
            desertSections.Clear();
            desertCandidates.Clear();
            desertScanCells.Clear();
            desertRemovalCells.Clear();
            nextDesertDiscoveryTime = 0f;
            northernDesertMaterial?.Dispose();
            southernDesertMaterial?.Dispose();
            northernDesertMaterial = null;
            southernDesertMaterial = null;
        }

        private static void DestroyDesertTile(DesertRuntimeEntry entry)
        {
            if (entry.Tile == null) return;
            entry.Tile.SetCollisionEnabled(false);
            entry.Tile.gameObject.SetActive(false);
            DestroyUnityObject(entry.Tile.gameObject);
            entry.Tile = null;
        }

        private float CoastSubmersion(WorldSectionCell coast, bool inlandSouth, Vector3 position,
            bool connectsToInlandTerrain = true)
        {
            var distance = coast.DistanceFromSection(position);
            if (!connectsToInlandTerrain) return IslandRuntime.Lod3Submersion(distance, Lod3DistanceMetres);
            var inlandDistance = (float)(inlandSouth ? coast.CentreZ - position.z : position.z - coast.CentreZ);
            return IslandRuntime.CoastalHorizonSubmersion(distance, inlandDistance, Lod3DistanceMetres);
        }
    }
}
