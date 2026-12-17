using System;
using System.Runtime.InteropServices;
using UnityEngine;

namespace Motu.Interop
{
    internal static class WildlifeCoastNative
    {
        [StructLayout(LayoutKind.Sequential)]
        internal struct Sample
        {
            internal Vector3 Nearest;
            internal Vector2 Inland;
            internal uint IsSea;
        }

        static WildlifeCoastNative()
        {
            NativeAbi.EnsureCompatible();
            if (GetWildlifeCoastApiVersion() != 1 || Marshal.SizeOf<Sample>() != 24)
                throw new InvalidOperationException("Wildlife coast queries require the matching native library. Rebuild and restart Unity.");
        }

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        private static extern uint GetWildlifeCoastApiVersion();

        // Worker only, after grading and before retiring the resident island.
        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        [return: MarshalAs(UnmanagedType.I1)]
        internal static extern bool PrepareWildlifeCoast(IntPtr handle);

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        internal static extern byte TryGetWildlifeCoast(IntPtr handle, Vector3 nativePoint,
            float radiusMetres, out Sample result);
    }
}
