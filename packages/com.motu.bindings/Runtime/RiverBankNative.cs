using System;
using System.Runtime.InteropServices;
using UnityEngine;

namespace Motu.Interop
{
    internal static class RiverBankNative
    {
        static RiverBankNative()
        {
            NativeAbi.EnsureCompatible();
            if (GetRiverBankApiVersion() != 1)
                throw new InvalidOperationException("Riverbank queries require the matching native library. Rebuild and restart Unity.");
        }

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        private static extern uint GetRiverBankApiVersion();

        // Run once on the preparation worker after final grading, or under a worker lease.
        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        internal static extern byte PrepareRiverBanks(IntPtr handle, uint divisions);

        // Tile is y * divisions + x. Origin and result use native normalized XY and Z up.
        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        internal static extern byte TryGetNearestRiverBank(IntPtr handle, uint divisions, uint tile,
            Vector3 origin, out Vector3 position);
    }
}
