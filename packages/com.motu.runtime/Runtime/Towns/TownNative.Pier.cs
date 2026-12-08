using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using UnityEngine;

namespace Motu.Towns
{
    internal static partial class TownNative
    {
        private const int MaximumHarbourFitAttempts = 4;

        [DllImport("motu_building", CallingConvention = CallingConvention.Cdecl)]
        private static extern int FindMotuCapitalMouth([MarshalAs(UnmanagedType.LPUTF8Str)] string input,
            byte multiple, [Out] float[] position);

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr SurveyCoastalCapitalPiers(IntPtr island, float mouthX, float mouthY);

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        private static extern int CommitCoastalTownHarbour(IntPtr island,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string roads, [MarshalAs(UnmanagedType.LPUTF8Str)] string layout,
            ulong seed, out IntPtr report);

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr PrepareCoastalCapitalPier(IntPtr island,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string json);

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr PrepareCoastalFallbackPier(IntPtr island,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string json);

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        private static extern int ConnectStartingHarbourAccess(IntPtr island,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string json);

        [Serializable] private class PierRequest
        {
            public float[] centre;
            public TownTrackBlocker[] blockers;
            public ulong seed;
        }

        [Serializable] private sealed class SettlementPierRequest : PierRequest
        {
            public float[] mouth;
        }

        [Serializable] private sealed class CoastalPierRequest : PierRequest
        {
            public bool harbour;
        }

        [Serializable] private sealed class CapitalPierReport
        {
            public TownCapitalPier pier;
            public string reason;
        }

        [Serializable] internal sealed class PierCandidateLanding
        {
            public float[] start;
        }

        [Serializable] private sealed class PierCandidateExclusions
        {
            public List<PierCandidateLanding> landings;
        }

        private static string SurveyPierCandidates(IntPtr island, string input, bool multiple)
        {
            var position = new float[2];
            var status = FindMotuCapitalMouth(input, (byte)(multiple ? 1 : 0), position);
            if (status < 0) throw Error("Capital outlet survey", GetLastMotuTownError());
            if (status == 0) return null;
            var survey = SurveyCoastalCapitalPiers(island, position[0], position[1]);
            if (survey == IntPtr.Zero) throw Error("Capital pier survey", GetLastCoastalTownError());
            var candidates = ReadPierReport(survey);
            return candidates == "[]" ? null : candidates;
        }

        private static TownPreparedData PrepareTownRoads(IntPtr island, ulong seed, string candidates,
            Func<string, List<PierCandidateLanding>, TownPreparedData> plan)
        {
            var excluded = new List<PierCandidateLanding>(MaximumHarbourFitAttempts);
            for (var attempt = 0; candidates != null && attempt < MaximumHarbourFitAttempts; attempt++)
            {
                var trial = plan(candidates, excluded);
                if (string.IsNullOrEmpty(trial.pier_layout_json)) break;
                var status = CommitCoastalTownHarbour(island, trial.roads_json, trial.pier_layout_json, seed, out var report);
                if (status == 1 && report != IntPtr.Zero)
                {
                    ApplyCapitalPierReport(trial, ReadPierReport(report));
                    if (trial.pier == null)
                        throw new InvalidOperationException("The native harbour commit returned an invalid pier report.");
                    return trial;
                }
                if (status != RoadGeometryRejected) throw Error("Town harbour preparation", GetLastCoastalTownError());
                var landing = JsonUtility.FromJson<PierCandidateLanding>(trial.pier_layout_json);
                if (landing?.start?.Length != 3)
                    throw new InvalidOperationException("The town planner returned an invalid pier landing.");
                excluded.Add(landing);
            }

            var town = plan(null, null);
            if (string.IsNullOrEmpty(town.roads_json)) return town;
            var roadStatus = ApplyCoastalTownRoadsJson(island, town.roads_json);
            if (roadStatus == 1) return town;
            if (roadStatus != RoadGeometryRejected) throw Error("Town road grading", GetLastCoastalTownError());
            Debug.LogWarning("Coastal settlements omitted after native road grading rejected the network: "
                + Marshal.PtrToStringUTF8(GetLastCoastalTownError()));
            return null;
        }

        private static void LinkSettlementPier(IntPtr island, TownPreparedData town, ulong seed)
        {
            if (town.pier != null)
            {
                town.pier.settlement = Array.Find(town.settlements ?? Array.Empty<TownSettlement>(),
                    settlement => settlement?.kind == "capital");
                return;
            }
            PrepareSettlementPier(town,
                settlement => PrepareSettlementPierReport(island, town, settlement, seed),
                centre => PrepareCoastalPierReport(island, town, centre, seed));
        }

        internal static void PrepareSettlementPier(TownPreparedData town, Func<TownSettlement, string> prepare,
            Func<float[], string> prepareCoast)
        {
            if (town.pier != null) return;
            var settlements = town.settlements ?? Array.Empty<TownSettlement>();
            var capital = Array.Find(settlements, settlement => settlement?.kind == "capital");
            if (TrySite(capital, TownPierSite.Capital)) return;
            foreach (var settlement in settlements)
                if (settlement?.kind == "village" && TrySite(settlement, TownPierSite.Village)) return;
            var coastReport = prepareCoast(capital?.centre?.Length == 2 ? capital.centre : null);
            if (coastReport != null) ApplyCapitalPierReport(town, coastReport, TownPierSite.Coast);

            bool TrySite(TownSettlement settlement, TownPierSite site)
            {
                if (settlement == null || settlement.building_count <= 0
                    || settlement.centre?.Length != 2 || settlement.mouth?.Length != 2)
                    return false;
                var report = prepare(settlement);
                if (report == null) return false;
                ApplyCapitalPierReport(town, report, site);
                if (town.pier == null) return false;
                // The same settlement receives its generated name during cart-track planning.
                town.pier.settlement = settlement;
                return true;
            }
        }

        private static string PrepareSettlementPierReport(IntPtr island, TownPreparedData town,
            TownSettlement settlement, ulong seed)
        {
            var request = new SettlementPierRequest
            {
                centre = settlement.centre,
                mouth = settlement.mouth,
                blockers = town.routing_blockers ?? Array.Empty<TownTrackBlocker>(),
                seed = seed,
            };
            return PreparePierReport(island, town, request, PrepareCoastalCapitalPier);
        }

        private static string PrepareCoastalPierReport(IntPtr island, TownPreparedData town, float[] centre, ulong seed,
            bool harbour = false)
        {
            var request = CreateCoastalPierRequest(town, centre, seed, harbour);
            return PreparePierReport(island, town, request, PrepareCoastalFallbackPier);
        }

        private static CoastalPierRequest CreateCoastalPierRequest(TownPreparedData town, float[] centre, ulong seed,
            bool harbour)
        {
            const float midpoint = TownRenderer.NativeWorldSizeMetres * .5f;
            return new CoastalPierRequest
            {
                centre = centre ?? new[] { midpoint, midpoint },
                blockers = town.routing_blockers ?? Array.Empty<TownTrackBlocker>(),
                seed = seed,
                harbour = harbour,
            };
        }

        private static TownPreparedData PrepareCoastalPierWithoutTowns(IntPtr island, ulong seed, bool harbour)
        {
            var town = new TownPreparedData();
            PrepareOpenCoastPier(island, town, seed, harbour);
            return town.pier != null ? town : null;
        }

        private static void CompleteStartingHarbour(IntPtr island, TownPreparedData town, TownPreparedData prepared,
            ulong seed)
        {
            if (prepared.pier == null)
            {
                PrepareOpenCoastPier(island, town, seed, harbour: true);
                return;
            }

            town.pier = prepared.pier;
            town.pierDiagnostic = prepared.pierDiagnostic;
            var request = CreateCoastalPierRequest(town, null, seed, harbour: true);
            var status = ConnectStartingHarbourAccess(island, JsonUtility.ToJson(request));
            if (status < 0) throw Error("Starting harbour access", GetLastCoastalTownError());
            if (status == 1)
            {
                town.pier.access_connected = true;
                town.pierDiagnostic = null;
            }
        }

        private static void PrepareOpenCoastPier(IntPtr island, TownPreparedData town, ulong seed, bool harbour,
            bool reportMissing = true)
        {
            var report = PrepareCoastalPierReport(island, town, null, seed, harbour);
            if (report == null) return;
            ApplyCapitalPierReport(town, report, TownPierSite.Coast, requireHarbourWall: harbour);
            if (harbour && reportMissing) ReportMissingStartingHarbour(town);
        }

        private static void ReportMissingStartingHarbour(TownPreparedData town)
        {
            if (town.pier == null)
                Debug.LogWarning($"Starting harbour unavailable ({town.pierDiagnostic ?? "no surveyed berth"}).");
        }

        private static string PreparePierReport(IntPtr island, TownPreparedData town, PierRequest request,
            Func<IntPtr, string, IntPtr> prepare)
        {
            IntPtr report;
            try { report = prepare(island, JsonUtility.ToJson(request)); }
            catch (EntryPointNotFoundException)
            {
                if (town.pierDiagnostic != "native_pier_unavailable")
                    Debug.LogWarning("The loaded island library does not support this pier search. Install the matching library and restart Unity.");
                town.pierDiagnostic = "native_pier_unavailable";
                return null;
            }
            if (report == IntPtr.Zero)
            {
                town.pierDiagnostic = "native_pier_preparation_failed";
                Debug.LogWarning("Pier preparation failed: " + Marshal.PtrToStringUTF8(GetLastCoastalTownError()));
                return null;
            }
            return ReadPierReport(report);
        }

        private static string ReadPierReport(IntPtr report)
        {
            try { return Marshal.PtrToStringUTF8(report); }
            finally { FreeCoastalTownJson(report); }
        }

        internal static void ApplyCapitalPierReport(TownPreparedData town, string json,
            TownPierSite site = TownPierSite.Capital, bool requireHarbourWall = false)
        {
            var plan = JsonUtility.FromJson<CapitalPierReport>(json);
            // JsonUtility can materialize a null pier and its nested clearance as empty objects.
            var pier = plan?.pier;
            town.pier = !string.IsNullOrEmpty(pier?.id) && pier.berth != null ? pier : null;
            town.pierDiagnostic = plan?.reason;
            if (town.pier == null) return;
            if (requireHarbourWall && !pier.HasWall)
            {
                town.pier = null;
                town.pierDiagnostic = "starting_harbour_wall_missing";
                return;
            }
            pier.site = site;
        }
    }
}
