using System;
using System.Runtime.InteropServices;
using UnityEngine;

namespace Motu.Interop
{
    internal static class ReedInstancesNative
    {
        [StructLayout(LayoutKind.Sequential)]
        internal struct Instance
        {
            internal Vector3 root, groundNormal;
            internal float heightMetres, widthMetres, variant, tint, stiffness, phase;
        }

        [StructLayout(LayoutKind.Sequential)]
        internal struct Export
        {
            internal IntPtr handle, data;
            internal uint length;
            internal IntPtr tileOffsets;
            internal uint tileOffsetsLength, tileResolution;
        }

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        internal static extern void CreateReedInstances(IntPtr handle, out Export output);

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        internal static extern void ReleaseReedInstances(ref Export output);
    }
}
