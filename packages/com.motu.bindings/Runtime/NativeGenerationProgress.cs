using System;
using System.Runtime.InteropServices;
using System.Threading;

namespace Motu.Interop
{
    // These values are the phase IDs in CreateMotuWithProgressV1, not percentages.
    internal enum NativeGenerationStage
    {
        None = 0, Landform = 1, Drainage = 2, Valleys = 3, Slopes = 4, Erosion = 5,
        SurfaceDetail = 6, Rivers = 7, Lakes = 8, DistantTerrain = 9, RiverBanks = 10,
        TerrainIndex = 11, Caves = 12, Rocks = 13, Reeds = 14, Forest = 15,
        Shrubs = 16, Ferns = 17, Materials = 18
    }

    internal sealed class NativeGenerationProgress
    {
        private static volatile bool unavailable;
        private static volatile bool atlasUnavailable;
        // Word zero belongs to terrain creation. Words one and two belong to
        // independent texture tasks that can run in parallel on the same island.
        private readonly int[] word = new int[3];
        internal NativeGenerationStage Stage => (NativeGenerationStage)Volatile.Read(ref word[0]);

        internal int AtlasProgress => Volatile.Read(ref word[1]) + Volatile.Read(ref word[2]);

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        private static extern byte CreateTerrainSurfaceAtlasWithProgressV1(IntPtr handle, int lod, int dimension,
            out MotuNative.ExportSurfaceMaps output, IntPtr progress);

        internal byte CreateAtlas(IntPtr handle, int lod, int dimension, out MotuNative.ExportSurfaceMaps output)
        {
            if (atlasUnavailable || (lod != 1 && lod != 2))
                return MotuNative.CreateTerrainSurfaceAtlas(handle, lod, dimension, out output);

            var pin = GCHandle.Alloc(word, GCHandleType.Pinned);
            try
            {
                var address = IntPtr.Add(pin.AddrOfPinnedObject(), lod * sizeof(int));
                return CreateTerrainSurfaceAtlasWithProgressV1(handle, lod, dimension, out output, address);
            }
            catch (EntryPointNotFoundException)
            {
                atlasUnavailable = true;
                return MotuNative.CreateTerrainSurfaceAtlas(handle, lod, dimension, out output);
            }
            finally { pin.Free(); }
        }

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr CreateMotuPolarCoastalStripV1(int seed, ref MotuNative.Options options,
            ref CaveNative.Options caves, ref CaveNative.NetworkOptions network, ref CaveNative.WalkOptions walk,
            ref CoastalStripNative.Options strip, IntPtr progress);

        internal static IntPtr CreatePolarCoast(int seed, ref MotuNative.Options options,
            ref CaveNative.Options caves, ref CaveNative.NetworkOptions network, ref CaveNative.WalkOptions walk,
            ref CoastalStripNative.Options strip, NativeGenerationProgress progress)
        {
            // Horizon-only generation has no progress reader.
            GCHandle pin = default;
            try
            {
                if (progress != null) pin = GCHandle.Alloc(progress.word, GCHandleType.Pinned);
                return CreateMotuPolarCoastalStripV1(seed, ref options, ref caves, ref network, ref walk,
                    ref strip, pin.IsAllocated ? pin.AddrOfPinnedObject() : IntPtr.Zero);
            }
            catch (EntryPointNotFoundException error)
            {
                // Falling back to the ordinary coast would pollute the polar snapshot cache.
                throw new InvalidOperationException("Polar coasts require the updated Motu library. Restart Unity after installing it.", error);
            }
            finally { if (pin.IsAllocated) pin.Free(); }
        }

        // Both signatures bind the same function. A null strip selects an ordinary island.
        [DllImport("motu", EntryPoint = "CreateMotuWithProgressV1", CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr CreateIsland(int seed, ref MotuNative.Options options,
            ref MotuNative.ForestOptions forest, ref MotuNative.ReedOptions reeds, ref MotuNative.FernOptions ferns,
            ref CaveNative.Options caves, ref CaveNative.NetworkOptions network, ref CaveNative.WalkOptions walk,
            ref HybridForestNative.Options hybrid, IntPtr noStrip, IntPtr progress);

        [DllImport("motu", EntryPoint = "CreateMotuWithProgressV1", CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr CreateCoast(int seed, ref MotuNative.Options options,
            ref MotuNative.ForestOptions forest, ref MotuNative.ReedOptions reeds, ref MotuNative.FernOptions ferns,
            ref CaveNative.Options caves, ref CaveNative.NetworkOptions network, ref CaveNative.WalkOptions walk,
            ref HybridForestNative.Options hybrid, ref CoastalStripNative.Options strip, IntPtr progress);

        // False means the loaded plugin predates progress. A null result from the native
        // generator itself is an error and must never cause a second generation attempt.
        internal bool TryCreate(int seed, ref MotuNative.Options options, ref MotuNative.ForestOptions forest,
            ref MotuNative.ReedOptions reeds, ref MotuNative.FernOptions ferns, ref CaveNative.Options caves,
            ref CaveNative.NetworkOptions network, ref CaveNative.WalkOptions walk, ref HybridForestNative.Options hybrid,
            CoastalStripNative.Options? coast, out IntPtr handle)
        {
            handle = IntPtr.Zero;
            if (unavailable) return false;
            NativeAbi.EnsureCompatible();
            // Pin this request's progress storage only during the synchronous call. Readers
            // always use the managed array, including after cancellation or completion.
            var pin = GCHandle.Alloc(word, GCHandleType.Pinned);
            try
            {
                var address = pin.AddrOfPinnedObject();
                handle = coast is CoastalStripNative.Options strip
                    ? CreateCoast(seed, ref options, ref forest, ref reeds, ref ferns, ref caves,
                        ref network, ref walk, ref hybrid, ref strip, address)
                    : CreateIsland(seed, ref options, ref forest, ref reeds, ref ferns, ref caves,
                        ref network, ref walk, ref hybrid, IntPtr.Zero, address);
                return true;
            }
            catch (EntryPointNotFoundException)
            {
                unavailable = true;
                return false;
            }
            finally { pin.Free(); }
        }
    }
}
