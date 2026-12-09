using System;
using System.Threading;
using System.Threading.Tasks;

namespace Motu.Islands
{
    internal static class IslandGenerationWorker
    {
        // Native generation and export can each retain large meshes. Queue before using a worker.
        private static readonly SemaphoreSlim PreparationGate = new SemaphoreSlim(1, 1);

        internal static async Task<IslandPreparedMesh> GenerateHorizonAsync(
            IslandGenerationRequest request, CancellationToken cancellationToken)
        {
            if (request == null) throw new System.ArgumentNullException(nameof(request));
            await PreparationGate.WaitAsync(cancellationToken).ConfigureAwait(false);
            try
            {
                return await Task.Run(() => IslandPreparationPipeline.PrepareHorizon(request, cancellationToken),
                    cancellationToken).ConfigureAwait(false);
            }
            finally { PreparationGate.Release(); }
        }

        internal static async Task<IslandPreparedData> GenerateAsync(
            IslandGenerationRequest request, CancellationToken cancellationToken, bool prepareNavigation = true,
            Action<float> reportProgress = null, Func<bool> loadInForeground = null)
        {
            if (request == null) throw new System.ArgumentNullException(nameof(request));
            await PreparationGate.WaitAsync(cancellationToken).ConfigureAwait(false);
            try
            {
                return await Task.Run(() => IslandPreparationPipeline.PrepareIsland(
                        request, cancellationToken, prepareNavigation, reportProgress, loadInForeground),
                    cancellationToken).ConfigureAwait(false);
            }
            finally { PreparationGate.Release(); }
        }
    }
}
