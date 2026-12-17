using System;
using System.Runtime.InteropServices;
using UnityEngine;

namespace Motu.Interop
{
    internal static class TimberNative
    {
        static TimberNative()
        {
            NativeAbi.EnsureCompatible();
            if (GetTimberApiVersion() != 1)
                throw new InvalidOperationException("Timber queries require the matching native library. Rebuild and restart Unity.");
        }

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        private static extern uint GetTimberApiVersion();

        // Prepare after grading and settlement work on a worker holding the island alive.
        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        internal static extern byte PrepareTimber(IntPtr handle, uint divisions);

        // Tile is y * divisions + x. Origin and result use native normalized XY and Z up.
        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        internal static extern byte TryGetNearestTimber(IntPtr handle, uint divisions, uint tile,
            Vector3 origin, out Vector3 position);
    }
}
