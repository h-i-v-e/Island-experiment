using System.Runtime.InteropServices;

namespace Motu.Interop
{
    public static class SeaNameNative
    {
        [DllImport("motu", CallingConvention = CallingConvention.Cdecl)]
        private static extern int GenerateMotuSeaName(ulong seed, [Out] byte[] output, int capacity);

        public static int Generate(ulong seed, byte[] utf8) => GenerateMotuSeaName(seed, utf8, utf8.Length);
    }
}
