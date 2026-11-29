using System;
using System.Runtime.InteropServices;
using UnityEngine;

namespace Motu.Towns
{
    internal static partial class TownNative
    {
        [DllImport("motu_building", CallingConvention = CallingConvention.Cdecl)]
        private static extern int FindMotuCapitalMouth([MarshalAs(UnmanagedType.LPUTF8Str)] string input,
            byte multiple, [Out] float[] position);

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr SurveyCoastalCapitalPiers(IntPtr island, float mouthX, float mouthY);

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr ExportPavedCapitalPier(IntPtr island,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string layout, ulong seed);

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr PrepareCoastalCapitalPier(IntPtr island,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string json);

        [Serializable] private sealed class CapitalPierRequest
        {
            public float[] centre, mouth;
            public TownTrackBlocker[] blockers;
            public ulong seed;
        }

        [Serializable] private sealed class CapitalPierReport
        {
            public TownCapitalPier pier;
            public string reason;
        }

        private static string SurveyPierCandidates(IntPtr island, string input, bool multiple)
        {
            var position = new float[2];
            var status = FindMotuCapitalMouth(input, (byte)(multiple ? 1 : 0), position);
            if (status < 0) throw Error("Capital outlet survey", GetLastMotuTownError());
            if (status == 0) return null;
            var survey = SurveyCoastalCapitalPiers(island, position[0], position[1]);
            if (survey == IntPtr.Zero) throw Error("Capital pier survey", GetLastCoastalTownError());
            try { return Marshal.PtrToStringUTF8(survey); }
            finally { FreeCoastalTownJson(survey); }
        }

        private static void ExportCapitalPier(IntPtr island, TownPreparedData town, ulong seed)
        {
            if (!string.IsNullOrEmpty(town.pier_layout_json))
            {
                var report = ExportPavedCapitalPier(island, town.pier_layout_json, seed);
                if (report == IntPtr.Zero) throw Error("Paved capital pier export", GetLastCoastalTownError());
                ReadCapitalPier(town, report);
            }
            if (town.pier == null)
            {
                town.pier_layout_json = null;
                try
                {
                    PrepareSettlementPier(town, settlement => PreparePierReport(island, town, settlement, seed));
                }
                catch (EntryPointNotFoundException)
                {
                    town.pierDiagnostic = "native_pier_unavailable";
                    Debug.LogWarning("The loaded island library does not support coastal piers. Install the matching library and restart Unity.");
                }
            }
        }

        internal static void PrepareSettlementPier(TownPreparedData town, Func<TownSettlement, string> prepare)
        {
            if (town.pier != null) return;
            var settlements = town.settlements ?? Array.Empty<TownSettlement>();
            if (TrySite(Array.Find(settlements, settlement => settlement?.kind == "capital"))) return;
            foreach (var settlement in settlements)
                if (settlement?.kind == "village" && TrySite(settlement)) return;

            bool TrySite(TownSettlement settlement)
            {
                if (settlement == null || settlement.building_count <= 0
                    || settlement.centre?.Length != 2 || settlement.mouth?.Length != 2)
                    return false;
                var report = prepare(settlement);
                if (report == null) return false;
                ApplyCapitalPierReport(town, report);
                if (town.pier == null) return false;
                town.pier.village = settlement.kind == "village";
                return true;
            }
        }

        private static string PreparePierReport(IntPtr island, TownPreparedData town, TownSettlement settlement, ulong seed)
        {
            var request = new CapitalPierRequest
            {
                centre = settlement.centre,
                mouth = settlement.mouth,
                blockers = town.routing_blockers ?? Array.Empty<TownTrackBlocker>(),
                seed = seed,
            };
            var report = PrepareCoastalCapitalPier(island, JsonUtility.ToJson(request));
            if (report == IntPtr.Zero)
            {
                town.pierDiagnostic = "native_pier_preparation_failed";
                Debug.LogWarning("Settlement pier preparation failed: " + Marshal.PtrToStringUTF8(GetLastCoastalTownError()));
                return null;
            }
            return ReadPierReport(report);
        }

        private static void ReadCapitalPier(TownPreparedData town, IntPtr report) =>
            ApplyCapitalPierReport(town, ReadPierReport(report));

        private static string ReadPierReport(IntPtr report)
        {
            try { return Marshal.PtrToStringUTF8(report); }
            finally { FreeCoastalTownJson(report); }
        }

        internal static void ApplyCapitalPierReport(TownPreparedData town, string json)
        {
            var plan = JsonUtility.FromJson<CapitalPierReport>(json);
            // JsonUtility can materialize a null pier and its nested clearance as empty objects.
            var pier = plan?.pier;
            town.pier = !string.IsNullOrEmpty(pier?.id) && pier.berth != null ? pier : null;
            town.pierDiagnostic = plan?.reason;
        }
    }
}
