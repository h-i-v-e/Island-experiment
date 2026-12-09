using System;
using System.Diagnostics;
using System.Threading;
using System.Threading.Tasks;

namespace Motu.World
{
    internal sealed class UnityFrameBudget
    {
        private readonly double milliseconds;
        private readonly Func<bool> loadInForeground;
        private readonly Stopwatch stopwatch = Stopwatch.StartNew();

        internal double MillisecondsPerFrame => milliseconds;

        internal UnityFrameBudget(float millisecondsPerFrame, Func<bool> loadInForeground = null)
        {
            this.loadInForeground = loadInForeground;
            milliseconds = millisecondsPerFrame > 0f
                ? millisecondsPerFrame
                : 4.0;
        }

        internal async Task YieldIfExceededAsync(
            CancellationToken cancellationToken,
            bool force = false)
        {
            cancellationToken.ThrowIfCancellationRequested();
            if (loadInForeground?.Invoke() == true
                || (!force && stopwatch.Elapsed.TotalMilliseconds < milliseconds))
            {
                return;
            }

            await Task.Yield();
            cancellationToken.ThrowIfCancellationRequested();
            stopwatch.Restart();
        }
    }
}
