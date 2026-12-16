using System;
using System.Runtime.InteropServices;
using UnityEngine;

namespace Motu.Interop
{
    internal static class HybridForestNative
    {
        static HybridForestNative() => NativeAbi.EnsureCompatible();
        internal const uint CatalogVersion = 6;
        private const string Library = "motu";

        [StructLayout(LayoutKind.Sequential)]
        internal struct Options
        {
            internal float latitudeDegrees, altitudeCooling;
            internal uint variantsPerSpecies;
        }
        // Native XY plane, Z-up; converted once when constructing instance matrices.
        [StructLayout(LayoutKind.Sequential)]
        internal struct Instance
        {
            internal Vector3 anchor;
            internal float yawRadians, scale;
            internal uint prototype;
        }

        [DllImport(Library, CallingConvention = CallingConvention.Cdecl)]
        internal static extern uint GetHybridForestCatalogVersion();

        [DllImport(Library, CallingConvention = CallingConvention.Cdecl)]
        internal static extern byte BakeHybridForestBark(uint species, uint resolution,
            out MotuNative.ExportMaterialTextureSet output);

        [DllImport(Library, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr CreateMotuWithHybridForest(int seed, ref MotuNative.Options options,
            ref MotuNative.ForestOptions forest, ref MotuNative.ReedOptions reeds, ref MotuNative.FernOptions ferns,
            ref CaveNative.Options caves, ref CaveNative.NetworkOptions network, ref CaveNative.WalkOptions walk,
            ref Options hybrid);

        [DllImport(Library, CallingConvention = CallingConvention.Cdecl)]
        internal static extern uint GetHybridForestInfo(IntPtr handle, out uint trees, out uint broadleafCount);

        [DllImport(Library, CallingConvention = CallingConvention.Cdecl)]
        internal static extern uint CopyHybridForestInstances(IntPtr handle, [Out] Instance[] instances, uint capacity);

        [DllImport(Library, CallingConvention = CallingConvention.Cdecl)]
        internal static extern uint CopyHybridForestShadowMask(IntPtr handle, uint resolution, [Out] byte[] pixels, uint capacity);

        [DllImport(Library, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void CreateHybridForestPrototypeMesh(IntPtr handle, uint prototype, uint kind,
            out MotuNative.ExportMesh mesh);

        [DllImport(Library, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void CreateBroadleafShrubPrototype(uint prototype, out MotuNative.ExportMesh mesh);

        [DllImport(Library, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void CreateForestLogMeshGrid(IntPtr handle, out MotuNative.ExportMeshGrid output);
    }
}
