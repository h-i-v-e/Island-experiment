using System;
using System.Runtime.InteropServices;

namespace Motu.Interop
{
    internal static class TownBindings
    {
        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        internal static extern uint GetCoastalTownApiVersion();

        [DllImport("motu_building", CallingConvention = CallingConvention.Cdecl)]
        internal static extern uint GetMotuTownApiVersion();

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr ExportCoastalTownInputJson(IntPtr island, ulong tileSeed);

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        internal static extern void FreeCoastalTownJson(IntPtr json);

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int ApplyCoastalTownRoadsJson(IntPtr island, [MarshalAs(UnmanagedType.LPUTF8Str)] string json);

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int PaintCoastalTownFootpaths(IntPtr island, [MarshalAs(UnmanagedType.LPUTF8Str)] string json);

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int SetCoastalTownClearanceJson(IntPtr island, [MarshalAs(UnmanagedType.LPUTF8Str)] string json);

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr PrepareCoastalCartTracks(IntPtr island, [MarshalAs(UnmanagedType.LPUTF8Str)] string json);

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr PrepareCoastalTownBridges(IntPtr island, [MarshalAs(UnmanagedType.LPUTF8Str)] string json);

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr GetLastCoastalTownError();

        [DllImport("motu_building", CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr CreateMotuTown([MarshalAs(UnmanagedType.LPUTF8Str)] string request,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string basePath);

        [DllImport("motu_building", CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr CreateMotuTownForeground([MarshalAs(UnmanagedType.LPUTF8Str)] string request,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string basePath);

        [DllImport("motu_building", CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr ExportMotuTownJson(IntPtr town);

        [DllImport("motu_building", CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr GetLastMotuTownError();

        [DllImport("motu_building", CallingConvention = CallingConvention.Cdecl)]
        internal static extern void DestroyMotuTown(IntPtr town);

        [DllImport("motu_building", CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr ExportMotuChurchStoneJson();

        // Borrowed, process-lifetime UTF-8. The native building library owns both templates.
        [DllImport("motu_building", CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr ExportMotuHarbourBuildingsJson();

        [DllImport("motu_building", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int FindMotuCapitalMouth([MarshalAs(UnmanagedType.LPUTF8Str)] string input,
            byte multiple, [Out] float[] position);

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr SurveyCoastalCapitalPiers(IntPtr island, float mouthX, float mouthY);

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int CommitCoastalTownHarbour(IntPtr island,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string roads, [MarshalAs(UnmanagedType.LPUTF8Str)] string layout,
            ulong seed, out IntPtr report);

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr PrepareCoastalCapitalPier(IntPtr island,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string json);

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr PrepareCoastalFallbackPier(IntPtr island,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string json);

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int ConnectStartingHarbourAccess(IntPtr island,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string json);

        [DllImport("motu_building", CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr CreateMotuColonyVillage([MarshalAs(UnmanagedType.LPUTF8Str)] string request,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string basePath);

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int ApplyColonyVillageJson(IntPtr island,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string json);

        [DllImport("motu_building", CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr CreateMotuPierVillage([MarshalAs(UnmanagedType.LPUTF8Str)] string request,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string basePath);

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr ExportCoastalPierVillageInputJson(IntPtr island, ulong tileSeed);

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int AppendCoastalPierVillageRoadsJson(IntPtr island,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string roads);

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr PrepareCoastalRoadDecorations(IntPtr island,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string json);

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr PrepareCoastalRoadsideFields(IntPtr island,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string json);

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr PrepareCoastalWheatFields(IntPtr island,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string json);
    }
}
