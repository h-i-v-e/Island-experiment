using System;
using System.Collections.Generic;
using System.Globalization;
using System.Runtime.InteropServices;
using System.IO;
using UnityEngine;

namespace Motu.Towns
{
    internal static partial class TownNative
    {
        internal const int ApiVersion = 3;
        private const int TownPackageSchemaVersion = 2;
        private const int RoadGeometryRejected = -1;

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        private static extern uint GetCoastalTownApiVersion();
        [DllImport("motu_building", CallingConvention = CallingConvention.Cdecl)]
        private static extern uint GetMotuTownApiVersion();
        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr ExportCoastalTownInputJson(IntPtr island, ulong tileSeed);
        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        private static extern void FreeCoastalTownJson(IntPtr json);
        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        private static extern int ApplyCoastalTownRoadsJson(IntPtr island, [MarshalAs(UnmanagedType.LPUTF8Str)] string json);
        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        private static extern int PaintCoastalTownFootpaths(IntPtr island, [MarshalAs(UnmanagedType.LPUTF8Str)] string json);
        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        private static extern int SetCoastalTownClearanceJson(IntPtr island, [MarshalAs(UnmanagedType.LPUTF8Str)] string json);
        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr PrepareCoastalCartTracks(IntPtr island, [MarshalAs(UnmanagedType.LPUTF8Str)] string json);
        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr PrepareCoastalTownBridges(IntPtr island, [MarshalAs(UnmanagedType.LPUTF8Str)] string json);
        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr GetLastCoastalTownError();
        [DllImport("motu_building", CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr CreateMotuTown([MarshalAs(UnmanagedType.LPUTF8Str)] string request,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string basePath);
        [DllImport("motu_building", CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr CreateMotuTownForeground([MarshalAs(UnmanagedType.LPUTF8Str)] string request,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string basePath);
        [DllImport("motu_building", CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr ExportMotuTownJson(IntPtr town);
        [DllImport("motu_building", CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr GetLastMotuTownError();
        [DllImport("motu_building", CallingConvention = CallingConvention.Cdecl)]
        private static extern void DestroyMotuTown(IntPtr town);

        [DllImport("motu_building", CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr ExportMotuChurchStoneJson();

        private static readonly Lazy<TownMaterial> churchStone = new Lazy<TownMaterial>(() =>
        {
            var json = ExportMotuChurchStoneJson();
            if (json == IntPtr.Zero) throw Error("Church stone export", GetLastMotuTownError());
            return JsonUtility.FromJson<TownMaterial>(Marshal.PtrToStringUTF8(json));
        });

        internal static TownMaterial ChurchStone => churchStone.Value;

        internal static TownPreparedData Prepare(IntPtr island, string recipeJson, ulong tileSeed,
            TownDependencyData[] dependencies = null, string villageRecipeJson = null,
            bool connectSettlements = true, bool connectCoastalSeams = false, Vector2? roadsideFieldWind = null,
            string settlementNameCorpus = null, uint coastalSectionCount = 0, TownRoadDecorationPrefab[] roadsidePrefabs = null,
            bool startingHarbour = false, bool loadInForeground = false)
        {
            if (string.IsNullOrEmpty(recipeJson))
                return startingHarbour ? PrepareCoastalPierWithoutTowns(island, tileSeed, startingHarbour) : null;
            if (GetCoastalTownApiVersion() != ApiVersion)
                throw new InvalidOperationException("The native coastal town libraries do not match this package. Install the matching libraries and restart Unity.");
            TownPreparedData startingPier = null;
            if (startingHarbour)
            {
                // Export the town survey after reserving the starting berth and its approach.
                startingPier = new TownPreparedData();
                PrepareOpenCoastPier(island, startingPier, tileSeed, harbour: true, reportMissing: false);
            }
            var inputJson = ReadTownTerrain(island, tileSeed);
            var pierCandidates = connectCoastalSeams && !startingHarbour
                ? SurveyPierCandidates(island, inputJson, villageRecipeJson != null) : null;
            TownPreparedData Plan(string candidates, List<PierCandidateLanding> excluded) => PlanPavedBridges(inputJson,
                inputWithExclusions => GenerateTown(recipeJson, inputWithExclusions, dependencies, villageRecipeJson,
                    candidates, excluded, loadInForeground),
                town => FitBridges(island, PavedCrossings(town), town.roads_json));
            var result = PrepareTownRoads(island, tileSeed, pierCandidates, Plan);
            if (result == null)
            {
                if (startingPier != null)
                {
                    ReportMissingStartingHarbour(startingPier);
                    result = startingPier.pier != null ? startingPier : null;
                }
                else if (connectCoastalSeams)
                    result = PrepareCoastalPierWithoutTowns(island, tileSeed, harbour: false);
                if (!AddPierVillage(island, result, villageRecipeJson, dependencies, tileSeed))
                    return result;
            }
            else
            {
                if (SetCoastalTownClearanceJson(island, result.clearance_json) != 1)
                    throw Error("Town decoration clearance", GetLastCoastalTownError());
                if (startingPier != null) CompleteStartingHarbour(island, result, startingPier, tileSeed);
                else if (connectCoastalSeams) LinkSettlementPier(island, result, tileSeed);
                AddPierVillage(island, result, villageRecipeJson, dependencies, tileSeed);
            }
            if (result.road_count > 0 && (result.stair_feet?.Length ?? 0) > 0)
                result.footpath_vertex_count = PaintFootpaths(island, result);
            if (connectSettlements && (villageRecipeJson != null || result.pier != null)
                && ((result.road_exits?.Length ?? 0) > 0 || connectCoastalSeams))
                result.cartTracks = PrepareCartTracks(island, result, connectCoastalSeams,
                    tileSeed, settlementNameCorpus, coastalSectionCount);
            AppendCartBridges(island, result);
            if ((result.wheat_fields?.Length ?? 0) != 0)
                result.wheat_fields = PrepareWheatFields(island, result);
            if ((result.cartTracks?.run_count ?? 0) > 0)
                result.roadsideFields = PrepareRoadsideFields(island, result, tileSeed, roadsideFieldWind);
            if ((roadsidePrefabs?.Length ?? 0) > 0)
                result.roadDecorations = PrepareRoadDecorations(island, result, tileSeed, roadsidePrefabs);
            return result;
        }

        private static string ReadTownTerrain(IntPtr island, ulong tileSeed)
            => ReadTownTerrain(ExportCoastalTownInputJson(island, tileSeed));

        private static string ReadTownTerrain(IntPtr input)
        {
            if (input == IntPtr.Zero) throw Error("Coastal town terrain export", GetLastCoastalTownError());
            try { return Marshal.PtrToStringUTF8(input); }
            finally { FreeCoastalTownJson(input); }
        }

        [Serializable]
        private sealed class FootpathRequest
        {
            public TownStairFoot[] feet;
            public TownTrackBlocker[] foundations;
        }

        private static int PaintFootpaths(IntPtr island, TownPreparedData town)
        {
            var request = new FootpathRequest
            {
                feet = town.stair_feet,
                foundations = town.footpath_blockers ?? Array.Empty<TownTrackBlocker>(),
            };
            var count = PaintCoastalTownFootpaths(island, JsonUtility.ToJson(request));
            if (count < 0) throw Error("Town stair footpath paint", GetLastCoastalTownError());
            return count;
        }

        [Serializable]
        private class CartTrackRequest
        {
            public TownRoadExit[] exits;
            public TownTrackBlocker[] blockers;
            public bool coast_seams;
            public int settlement_count;
            public TownSettlement[] settlements;
            public string name_seed, name_corpus;
            public uint section_count;
        }

        [Serializable]
        private sealed class PierCartTrackRequest : CartTrackRequest
        {
            public PierTrackLanding pier;
        }

        [Serializable]
        private sealed class PierTrackLanding
        {
            public float[] start, end;
            public TownTrackBlocker clearance;
        }

        private static TownCartTrackPlan PrepareCartTracks(IntPtr island, TownPreparedData town, bool coastSeams,
            ulong tileSeed, string settlementNameCorpus, uint coastalSectionCount)
        {
            // Keep room for road geometry in the bounded native JSON request.
            const int maxCorpusCharacters = 128 * 1024;
            if (settlementNameCorpus != null && settlementNameCorpus.Length > maxCorpusCharacters)
            {
                var lastLine = settlementNameCorpus.LastIndexOf('\n', maxCorpusCharacters - 1);
                settlementNameCorpus = lastLine >= 0 ? settlementNameCorpus.Substring(0, lastLine) : null;
            }
            var blockers = town.routing_blockers ?? Array.Empty<TownTrackBlocker>();
            var settlements = town.settlements ?? Array.Empty<TownSettlement>();
            CartTrackRequest request = new CartTrackRequest();
            var pier = town.pier;
            if (pier?.clearance != null && string.IsNullOrEmpty(town.pier_layout_json))
            {
                if (!(pier.access_connected && pier.settlement?.IsPierVillage == true)
                    && pier.start?.Length == 3 && pier.end?.Length == 3
                    && (town.road_exits?.Length ?? 0) > 0)
                {
                    request = new PierCartTrackRequest
                    {
                        pier = new PierTrackLanding { start = pier.start, end = pier.end, clearance = pier.clearance },
                    };
                }
                else
                {
                    Array.Resize(ref blockers, blockers.Length + 1);
                    blockers[blockers.Length - 1] = pier.clearance;
                }
            }
            request.exits = town.road_exits ?? Array.Empty<TownRoadExit>();
            request.blockers = blockers;
            request.coast_seams = coastSeams;
            request.settlement_count = settlements.Length;
            request.settlements = settlements;
            request.name_seed = tileSeed.ToString(CultureInfo.InvariantCulture);
            request.name_corpus = settlementNameCorpus;
            request.section_count = coastalSectionCount;
            var report = PrepareCoastalCartTracks(island, JsonUtility.ToJson(request));
            if (report == IntPtr.Zero)
            {
                Debug.LogWarning("Cart tracks could not be prepared: " + Marshal.PtrToStringUTF8(GetLastCoastalTownError()));
                return null;
            }
            try
            {
                var plan = JsonUtility.FromJson<TownCartTrackPlan>(Marshal.PtrToStringUTF8(report));
                if (pier != null && plan.pier_connected)
                {
                    pier.access_connected = true;
                    town.pierDiagnostic = null;
                }
                NameCartTrackDestinations(request.settlements, plan);
                var diagnostics = new List<TownCartTrackDiagnostic>(
                    plan.diagnostics ?? Array.Empty<TownCartTrackDiagnostic>());
                for (var index = 0; index < request.settlement_count; index++)
                {
                    if (town.settlements[index].building_count == 0
                        || Array.Exists(request.exits, exit => exit.settlement_index == index)) continue;
                    diagnostics.Add(new TownCartTrackDiagnostic
                    {
                        settlement_index = index,
                        reason = "no_outward_road_exit",
                    });
                }
                plan.diagnostics = diagnostics.ToArray();
                return plan;
            }
            finally { FreeCoastalTownJson(report); }
        }

        private static void NameCartTrackDestinations(TownSettlement[] settlements, TownCartTrackPlan plan)
        {
            var names = plan.settlement_names ?? Array.Empty<string>();
            for (var index = 0; index < Math.Min(settlements.Length, names.Length); ++index)
                settlements[index].name = names[index];
            var portals = plan.portal_names ?? Array.Empty<string>();
            foreach (var departure in plan.departures ?? Array.Empty<TownCartTrackDeparture>())
            {
                if ((uint)departure.destination_index < (uint)names.Length)
                    departure.destination_name = names[departure.destination_index];
                else if ((uint)departure.portal_side < (uint)portals.Length)
                    departure.destination_name = portals[departure.portal_side];
            }
        }

        internal static TownPreparedData Generate(string recipeJson, string inputJson,
            TownDependencyData[] dependencies = null, string villageRecipeJson = null, string pierCandidates = null,
            List<PierCandidateLanding> excludedPiers = null)
            => GenerateTown(recipeJson, inputJson, dependencies, villageRecipeJson, pierCandidates, excludedPiers, false);

        private static TownPreparedData GenerateTown(string recipeJson, string inputJson,
            TownDependencyData[] dependencies, string villageRecipeJson, string pierCandidates,
            List<PierCandidateLanding> excludedPiers, bool loadInForeground)
        {
            if (GetMotuTownApiVersion() != ApiVersion)
                throw new InvalidOperationException("The native town building library does not match this package. Install the matching library and restart Unity.");
            using var files = new DependencyFiles(dependencies);
            var village = villageRecipeJson == null ? "" : ",\"village\":" + villageRecipeJson;
            var piers = string.IsNullOrEmpty(pierCandidates) || pierCandidates == "[]" ? "" : ",\"pier_candidates\":" + pierCandidates;
            var exclusions = (excludedPiers?.Count ?? 0) == 0 ? "" : ",\"pier_exclusions\":"
                + JsonUtility.ToJson(new PierCandidateExclusions { landings = excludedPiers });
            string request = "{\"recipe\":" + recipeJson + ",\"input\":" + inputJson + village + piers + exclusions + "}";
            var town = CreateTown(request, files.directory ?? "", loadInForeground);
            var result = ReadTownExport(town);
            if (villageRecipeJson != null && result.settlements == null)
                throw new InvalidOperationException("The native town building library does not support coastal settlements. Install the matching library and restart Unity.");
            return result;
        }

        private static TownPreparedData ReadTownExport(IntPtr town)
        {
            if (town == IntPtr.Zero) throw Error("Town generation", GetLastMotuTownError());
            try
            {
                var json = ExportMotuTownJson(town);
                if (json == IntPtr.Zero) throw Error("Town export", GetLastMotuTownError());
                var result = JsonUtility.FromJson<TownPreparedData>(Marshal.PtrToStringUTF8(json));
                if (result == null || result.schema_version != TownPackageSchemaVersion || string.IsNullOrEmpty(result.clearance_json))
                    throw new InvalidOperationException("The native town returned an incompatible town package.");
                if (result.road_count > 0 && (string.IsNullOrEmpty(result.roads_json) || (result.road_mesh?.indices?.Length ?? 0) == 0))
                    throw new InvalidOperationException("The native town road package is missing its terrain or mesh data.");
                return result;
            }
            finally { DestroyMotuTown(town); }
        }

        private static IntPtr CreateTown(string request, string directory, bool loadInForeground)
        {
            if (loadInForeground)
            {
                try { return CreateMotuTownForeground(request, directory); }
                catch (EntryPointNotFoundException)
                {
                    // A Unity process can still have the earlier native plugin loaded.
                }
            }
            return CreateMotuTown(request, directory);
        }

        private static Exception Error(string operation, IntPtr message) =>
            new InvalidOperationException(operation + " failed: " + Marshal.PtrToStringUTF8(message));

        private sealed class DependencyFiles : IDisposable
        {
            internal readonly string directory;
            internal DependencyFiles(TownDependencyData[] dependencies)
            {
                if (dependencies == null || dependencies.Length == 0) return;
                directory = Path.Combine(Path.GetTempPath(), "MotuTownMaterials", Guid.NewGuid().ToString("N"));
                try
                {
                    Directory.CreateDirectory(directory);
                    foreach (var dependency in dependencies)
                        File.WriteAllText(Path.Combine(directory, dependency.fileName), dependency.json);
                }
                catch { Dispose(); throw; }
            }
            public void Dispose()
            {
                if (directory == null || !Directory.Exists(directory)) return;
                try { Directory.Delete(directory, true); }
                catch (IOException) { }
                catch (UnauthorizedAccessException) { }
            }
        }
    }
}
