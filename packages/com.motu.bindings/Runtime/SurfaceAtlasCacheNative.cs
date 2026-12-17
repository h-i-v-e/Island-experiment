using System;
using System.Runtime.InteropServices;

namespace Motu.Interop
{
    /// <summary>Optional native terrain UV and surface map cache for a finished island.</summary>
    public static class SurfaceAtlasCacheNative
    {
        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        private static extern int LoadMotuAtlasSnapshot(IntPtr handle,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string path, [In] byte[] key, int keyLength);

        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        private static extern int SaveMotuAtlasSnapshot(IntPtr handle,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string path, [In] byte[] key, int keyLength);

        /// <summary>
        /// Requires exclusive access to a newly prepared island. Call before sharing
        /// the handle with any worker or requesting the first atlas or mesh grid.
        /// </summary>
        public static int Load(IntPtr handle, string path, byte[] key) =>
            Snapshot(handle, path, key, save: false);

        /// <summary>Keep the island alive and unmodified until its completed atlases are saved.</summary>
        public static int Save(IntPtr handle, string path, byte[] key) =>
            Snapshot(handle, path, key, save: true);

        private static int Snapshot(IntPtr handle, string path, byte[] key, bool save)
        {
            if (handle == IntPtr.Zero || !PreparedIslandNative.ValidRequest(path, key)) return 1;
            try
            {
                return save
                    ? SaveMotuAtlasSnapshot(handle, path, key, key.Length)
                    : LoadMotuAtlasSnapshot(handle, path, key, key.Length);
            }
            catch (Exception error) when (error is EntryPointNotFoundException || error is DllNotFoundException)
            {
                // The editor may still be running a plugin without the sidecar API.
                return 4;
            }
        }
    }
}
