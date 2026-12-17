using System;
using System.Threading;

namespace Motu.Interop
{
    internal sealed class NativeIslandHandle : IDisposable
    {
        private static int activeCount;
        private readonly object sync = new object();
        private IntPtr value;
        private int references = 1;
        private bool disposed;

        internal static int ActiveCount => Volatile.Read(ref activeCount);

        internal NativeIslandHandle(IntPtr handle)
        {
            if (handle == IntPtr.Zero) throw new ArgumentException("A native island handle cannot be null.", nameof(handle));
            value = handle;
            Interlocked.Increment(ref activeCount);
        }

        internal bool IsValid { get { lock (sync) return !disposed; } }
        internal IntPtr Value
        {
            get
            {
                lock (sync)
                {
                    if (disposed) throw new ObjectDisposedException(nameof(NativeIslandHandle));
                    return value;
                }
            }
        }

        // Keep disposal outside this short native read without allocating a
        // worker lease for each main-thread ground query.
        internal bool TrySampleTerrainSurface(UnityEngine.Vector3 origin, UnityEngine.Vector3 down,
            out TerrainSurfaceNative.Sample sample)
        {
            lock (sync)
            {
                sample = default;
                return !disposed && TerrainSurfaceNative.TryGetAccurateTerrainSurface(value, origin, down, out sample) != 0;
            }
        }

        internal bool TryGetTerrainPeak(UnityEngine.Vector3 up, out UnityEngine.Vector3 peak)
        {
            lock (sync)
            {
                peak = default;
                return !disposed && TerrainPeakNative.TryGetTerrainPeak(value, up, out peak) != 0;
            }
        }

        internal bool TryGetNearestRiverBank(uint divisions, uint tile, UnityEngine.Vector3 origin,
            out UnityEngine.Vector3 position)
        {
            lock (sync)
            {
                position = default;
                return !disposed && RiverBankNative.TryGetNearestRiverBank(
                    value, divisions, tile, origin, out position) != 0;
            }
        }

        internal bool TryGetNearestTimber(uint divisions, uint tile, UnityEngine.Vector3 origin,
            out UnityEngine.Vector3 position)
        {
            lock (sync)
            {
                position = default;
                return !disposed && TimberNative.TryGetNearestTimber(
                    value, divisions, tile, origin, out position) != 0;
            }
        }

        // Preparation may take a full mesh pass. Keep the island alive without
        // holding the disposal lock while the worker builds its index.
        public bool PrepareWildlifeCoast()
        {
            Lease lease;
            lock (sync)
            {
                if (disposed) return false;
                references++;
                lease = new Lease(this, value);
            }
            using (lease) return WildlifeCoastNative.PrepareWildlifeCoast(lease.Value);
        }

        // Outside XY is allowed for seam searches. Only the owning section can
        // classify sea. A known result without a nearby coast has infinite position.
        public bool TryGetWildlifeCoast(UnityEngine.Vector3 nativePoint, float radiusMetres,
            out UnityEngine.Vector3 nearestNative, out UnityEngine.Vector2 inland, out bool isSea)
        {
            lock (sync)
            {
                nearestNative = UnityEngine.Vector3.positiveInfinity;
                inland = default;
                isSea = false;
                if (disposed || WildlifeCoastNative.TryGetWildlifeCoast(value, nativePoint,
                    radiusMetres, out var result) == 0) return false;
                nearestNative = result.Nearest;
                inland = result.Inland;
                isSea = result.IsSea != 0;
                return true;
            }
        }

        // A worker must hold a lease until all native reads and export copies end.
        // Runtime disposal never waits for that worker on Unity's main thread.
        internal Lease Acquire()
        {
            lock (sync)
            {
                if (disposed) throw new ObjectDisposedException(nameof(NativeIslandHandle));
                references++;
                return new Lease(this, value);
            }
        }

        public void Dispose()
        {
            lock (sync)
            {
                if (disposed) return;
                disposed = true;
            }
            ReleaseReference();
        }

        private void ReleaseReference()
        {
            IntPtr released;
            lock (sync)
            {
                if (--references != 0) return;
                released = value;
                value = IntPtr.Zero;
            }
            try { MotuNative.ReleaseMotu(released); }
            finally { Interlocked.Decrement(ref activeCount); }
        }

        internal sealed class Lease : IDisposable
        {
            private NativeIslandHandle owner;
            internal IntPtr Value { get; }
            internal Lease(NativeIslandHandle owner, IntPtr value)
            {
                this.owner = owner;
                Value = value;
            }
            public void Dispose() => Interlocked.Exchange(ref owner, null)?.ReleaseReference();
        }
    }
}
