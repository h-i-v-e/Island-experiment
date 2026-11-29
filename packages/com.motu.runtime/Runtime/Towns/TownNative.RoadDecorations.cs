using System;
using System.Collections.Generic;
using System.Globalization;
using System.Runtime.InteropServices;
using UnityEngine;

namespace Motu.Towns
{
    internal static partial class TownNative
    {
        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr PrepareCoastalRoadDecorations(IntPtr island,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string json);

        [Serializable] private sealed class RoadDecorationRequest
        {
            public string seed;
            public TownRoadDecorationPrefab[] prefabs;
            public TownTrackBlocker[] blockers;
            public RoadsideFieldObstacles roadside_fields;
            public RoadsideSign[] sign_positions;
        }

        [Serializable] private sealed class RoadsideFieldObstacles
        {
            public TownRoadsideField[] fields;
            public TownRoadsideWall[] walls;
            public TownRoadsideGate[] gates;
            public TownRoadsidePlanting[] bushes;
        }

        [Serializable] private sealed class RoadsideSign { public float[] position, direction; }
        [Serializable] private sealed class RoadDecorationReport { public TownRoadDecorationMarker[] markers; }

        private static TownRoadDecorationMarker[] PrepareRoadDecorations(IntPtr island, TownPreparedData town,
            ulong seed, TownRoadDecorationPrefab[] prefabs)
        {
            var signs = new List<RoadsideSign>();
            foreach (var departure in town.cartTracks?.departures ?? Array.Empty<TownCartTrackDeparture>())
                if (departure?.position?.Length == 3 && departure.direction?.Length == 2)
                    signs.Add(new RoadsideSign { position = departure.position, direction = departure.direction });

            var fields = town.roadsideFields;
            var request = new RoadDecorationRequest {
                seed = seed.ToString(CultureInfo.InvariantCulture),
                prefabs = prefabs, blockers = RoadsideBlockers(town), sign_positions = signs.ToArray(),
                roadside_fields = new RoadsideFieldObstacles {
                    fields = fields?.fields ?? Array.Empty<TownRoadsideField>(),
                    walls = fields?.walls ?? Array.Empty<TownRoadsideWall>(),
                    gates = fields?.gates ?? Array.Empty<TownRoadsideGate>(),
                    bushes = fields?.bushes ?? Array.Empty<TownRoadsidePlanting>(),
                },
            };
            var report = PrepareCoastalRoadDecorations(island, JsonUtility.ToJson(request));
            if (report == IntPtr.Zero) throw Error("Road decoration preparation", GetLastCoastalTownError());
            try
            {
                return JsonUtility.FromJson<RoadDecorationReport>(Marshal.PtrToStringUTF8(report))?.markers
                    ?? throw new InvalidOperationException("The native road decoration report is invalid.");
            }
            finally { FreeCoastalTownJson(report); }
        }
    }
}
