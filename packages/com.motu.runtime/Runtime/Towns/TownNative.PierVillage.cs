using System;
using System.Runtime.InteropServices;
using UnityEngine;

namespace Motu.Towns
{
    internal static partial class TownNative
    {
        private const float PierSettlementRadiusMetres = 100f;

        [DllImport("motu_building", CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr CreateMotuPierVillage([MarshalAs(UnmanagedType.LPUTF8Str)] string request,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string basePath);

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr ExportCoastalPierVillageInputJson(IntPtr island, ulong tileSeed);

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        private static extern int AppendCoastalPierVillageRoadsJson(IntPtr island,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string roads);

        [Serializable]
        private sealed class PierRoad
        {
            public float[] start, axis;
            public TownTrackBlocker footprint;
        }

        [Serializable]
        private sealed class PierVillageSurvey
        {
            public float[] landing;
            public TownTrackBlocker pier_clearance;
            public PierRoad pier_road;
            public bool roads_enabled;
        }

        private static bool AddPierVillage(IntPtr island, TownPreparedData town, string villageRecipe,
            TownDependencyData[] dependencies, ulong tileSeed)
        {
            var pier = town?.pier;
            if (pier?.start?.Length != 3 || string.IsNullOrEmpty(villageRecipe)
                || HasSettlementNearPier(town, pier.start))
                return false;

            TownPreparedData village;
            try
            {
                village = PreparePierVillage(island, town, villageRecipe, dependencies, tileSeed);
                if (village == null) return false;
                if (SetCoastalTownClearanceJson(island, village.clearance_json) != 1)
                    throw Error("Pier village decoration clearance", GetLastCoastalTownError());
            }
            catch (EntryPointNotFoundException)
            {
                Debug.LogWarning("Restart Unity to load the native library that supports pier villages.");
                return false;
            }
            catch (InvalidOperationException error)
            {
                Debug.LogWarning("Pier village could not be prepared. " + error.Message);
                return false;
            }

            MergePierVillage(town, village);
            return true;
        }

        private static TownPreparedData PreparePierVillage(IntPtr island, TownPreparedData town, string recipe,
            TownDependencyData[] dependencies, ulong tileSeed)
        {
            var pier = town.pier;
            var landing = new Vector2(pier.start[0], pier.start[1]);
            var axis = (new Vector2(pier.end[0], pier.end[1]) - landing).normalized;
            var site = new PierVillageSurvey
            {
                landing = new[] { landing.x, landing.y },
                pier_clearance = pier.clearance,
                pier_road = new PierRoad { start = pier.start, axis = new[] { axis.x, axis.y }, footprint = pier.clearance },
                roads_enabled = true,
            };
            var terrain = ReadTownTerrain(ExportCoastalPierVillageInputJson(island, tileSeed));
            var reservations = string.IsNullOrEmpty(town.clearance_json) ? "[]" : town.clearance_json;
            var prefix = "{\"recipe\":" + recipe + ",\"input\":" + terrain + ",\"reservations\":" + reservations + ",";
            using var files = new DependencyFiles(dependencies);
            TownPreparedData Generate() => ReadTownExport(
                CreateMotuPierVillage(prefix + JsonUtility.ToJson(site).Substring(1), files.directory ?? ""));

            var village = Generate();
            if (string.IsNullOrEmpty(village.roads_json) && (village.instances?.Length ?? 0) > 0)
                return village;
            if (!string.IsNullOrEmpty(village.roads_json))
            {
                var status = AppendCoastalPierVillageRoadsJson(island, village.roads_json);
                if (status == 1) return village;
                if (status != RoadGeometryRejected)
                    throw Error("Pier village road grading", GetLastCoastalTownError());
            }
            site.roads_enabled = false;
            village = Generate();
            return (village.instances?.Length ?? 0) > 0 ? village : null;
        }

        internal static bool HasSettlementNearPier(TownPreparedData town, float[] landing)
        {
            bool Near(float[] position)
            {
                if (position == null || position.Length < 2) return false;
                float dx = position[0] - landing[0], dy = position[1] - landing[1];
                return dx * dx + dy * dy <= PierSettlementRadiusMetres * PierSettlementRadiusMetres;
            }

            var settlements = town.settlements ?? Array.Empty<TownSettlement>();
            foreach (var settlement in settlements)
                if (settlement.building_count > 0 && Near(settlement.centre)) return true;
            foreach (var instance in town.instances ?? Array.Empty<TownInstance>())
                if (Near(instance.position)) return true;
            return false;
        }

        internal static void MergePierVillage(TownPreparedData town, TownPreparedData village)
        {
            int prototypeOffset = town.prototypes?.Length ?? 0;
            int settlementIndex = town.settlements?.Length ?? 0;
            foreach (var instance in village.instances)
            {
                instance.prototype_index += prototypeOffset;
                instance.settlement_index = settlementIndex;
            }
            var settlement = village.settlements[0];
            settlement.river_index = TownSettlement.PierVillageRiverIndex;
            town.pier.settlement = settlement;
            town.pier.site = TownPierSite.Village;
            if (village.pier_access_connected)
            {
                town.pier.access_connected = true;
                town.pierDiagnostic = null;
            }
            foreach (var exit in village.road_exits ?? Array.Empty<TownRoadExit>())
                exit.settlement_index = settlementIndex;

            town.schema_version = village.schema_version;
            town.seed ??= village.seed;
            if (!string.IsNullOrEmpty(village.clearance_json) && village.clearance_json != "[]")
                town.clearance_json = string.IsNullOrEmpty(town.clearance_json) || town.clearance_json == "[]"
                    ? village.clearance_json
                    : town.clearance_json.Substring(0, town.clearance_json.Length - 1) + "," + village.clearance_json.Substring(1);
            town.prototypes = Append(town.prototypes, village.prototypes);
            town.instances = Append(town.instances, village.instances);
            town.settlements = Append(town.settlements, village.settlements);
            town.supports = AppendMesh(town.supports, village.supports);
            town.road_mesh = AppendMesh(town.road_mesh, village.road_mesh);
            town.road_count += village.road_count;
            town.road_exits = Append(town.road_exits, village.road_exits);
            town.stair_feet = Append(town.stair_feet, village.stair_feet);
            town.footpath_blockers = Append(town.footpath_blockers, village.footpath_blockers);
            if (string.IsNullOrEmpty(town.roads_json)) town.roads_json = village.roads_json;
            // JsonUtility reads a native null material as an object with empty texture fields.
            if (string.IsNullOrEmpty(town.support_material?.albedo_png))
                town.support_material = village.support_material;
            town.support_colliders = Append(town.support_colliders, village.support_colliders);
            town.stair_colliders = Append(town.stair_colliders, village.stair_colliders);
            town.routing_blockers = Append(town.routing_blockers, village.routing_blockers);
            town.diagnostics = Append(town.diagnostics, village.diagnostics);
        }

        private static TownMesh AppendMesh(TownMesh existing, TownMesh added)
        {
            if ((existing?.positions?.Length ?? 0) == 0) return added;
            if ((added?.positions?.Length ?? 0) == 0) return existing;
            int vertexOffset = existing.positions.Length / 3;
            for (int i = 0; i < added.indices.Length; ++i)
                added.indices[i] += vertexOffset;
            return new TownMesh
            {
                positions = Append(existing.positions, added.positions),
                normals = Append(existing.normals, added.normals),
                uvs = Append(existing.uvs, added.uvs),
                grub_positions = Append(existing.grub_positions, added.grub_positions),
                indices = Append(existing.indices, added.indices),
            };
        }

        private static T[] Append<T>(T[] existing, T[] added)
        {
            if ((added?.Length ?? 0) == 0) return existing;
            if ((existing?.Length ?? 0) == 0) return added;
            int count = existing.Length;
            Array.Resize(ref existing, count + added.Length);
            Array.Copy(added, 0, existing, count, added.Length);
            return existing;
        }
    }
}
