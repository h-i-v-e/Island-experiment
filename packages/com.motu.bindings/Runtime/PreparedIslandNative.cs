using System;
using System.Runtime.InteropServices;

namespace Motu.Interop
{
    /// <summary>Optional cache for a finished island and its opaque managed town payload.</summary>
    public static class PreparedIslandNative
    {
        private const int MaximumTownBytes = 256 * 1024 * 1024;

        [StructLayout(LayoutKind.Sequential)]
        private struct PreparedSnapshot
        {
            internal IntPtr island, town, data;
            internal int length;
        }

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        private static extern int LoadPreparedMotuSnapshot(
            [MarshalAs(UnmanagedType.LPUTF8Str)] string path, [In] byte[] key, int keyLength,
            out PreparedSnapshot snapshot);

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        private static extern void ReleasePreparedTown(IntPtr town);

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        private static extern int SavePreparedMotuSnapshot(IntPtr handle,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string path, [In] byte[] key, int keyLength,
            [In] byte[] town, int townLength);

        internal static bool ValidRequest(string path, byte[] key) =>
            !string.IsNullOrEmpty(path) && path.IndexOf('\0') < 0 && key?.Length == 32;

        /// <summary>On success the caller owns a normal island handle and a managed copy of the town.</summary>
        public static IntPtr Load(string path, byte[] key, out byte[] town, out int status)
        {
            town = null;
            status = 1;
            if (!ValidRequest(path, key)) return IntPtr.Zero;

            PreparedSnapshot snapshot;
            try
            {
                status = LoadPreparedMotuSnapshot(path, key, key.Length, out snapshot);
            }
            catch (Exception error) when (error is EntryPointNotFoundException || error is DllNotFoundException)
            {
                // An editor may still have the previous plugin loaded until restart.
                status = 4;
                return IntPtr.Zero;
            }
            if (status != 0) return IntPtr.Zero;

            try
            {
                if (snapshot.island == IntPtr.Zero || snapshot.length < 0 || snapshot.length > MaximumTownBytes
                    || (snapshot.length > 0 && (snapshot.data == IntPtr.Zero || snapshot.town == IntPtr.Zero)))
                {
                    status = 3;
                    return IntPtr.Zero;
                }
                var bytes = snapshot.length == 0 ? Array.Empty<byte>() : new byte[snapshot.length];
                if (bytes.Length != 0) Marshal.Copy(snapshot.data, bytes, 0, bytes.Length);
                town = bytes;
                return snapshot.island;
            }
            finally
            {
                if (snapshot.town != IntPtr.Zero) ReleasePreparedTown(snapshot.town);
                if (town == null && snapshot.island != IntPtr.Zero) MotuNative.ReleaseMotu(snapshot.island);
            }
        }

        /// <summary>The caller must keep the island alive and unmodified until this call returns.</summary>
        public static int Save(IntPtr handle, string path, byte[] key, byte[] town)
        {
            if (handle == IntPtr.Zero || !ValidRequest(path, key) || town == null || town.Length > MaximumTownBytes)
                return 1;
            try
            {
                return SavePreparedMotuSnapshot(handle, path, key, key.Length, town, town.Length);
            }
            catch (Exception error) when (error is EntryPointNotFoundException || error is DllNotFoundException)
            {
                return 4;
            }
        }
    }
}
