using System;
using System.Collections.Generic;
using System.Threading;
using UnityEngine;
using Motu.Islands;

namespace Motu.World
{
    public sealed partial class IslandWorldManager
    {
        private void UpdateTravelPrediction(Vector3 targetPosition)
        {
            if (hasPreviousTargetPosition && Time.unscaledDeltaTime > 0f)
            {
                var instantaneous = (targetPosition - previousTargetPosition)
                    / Time.unscaledDeltaTime;
                instantaneous.y = 0f;
                var response = 1f - Mathf.Exp(-Time.unscaledDeltaTime * 3f);
                smoothedVelocity = Vector3.Lerp(smoothedVelocity, instantaneous, response);
            }
            else
            {
                smoothedVelocity = Vector3.zero;
                hasPreviousTargetPosition = true;
            }
            previousTargetPosition = targetPosition;
            var lookAhead = Vector3.ClampMagnitude(
                smoothedVelocity * velocityLookAheadSeconds,
                maximumLookAheadMetres);
            projectedGenerationPosition = targetPosition + lookAhead;
        }

        private void RefreshDiscovery(Vector3 currentPosition, Vector3 projectedPosition)
        {
            discoveryScanCells.Clear();
            AddDiscoveryCells(currentPosition);
            AddDiscoveryCells(projectedPosition);
            foreach (var cell in discoveryScanCells)
            {
                if (managedIslands.ContainsKey(cell))
                {
                    continue;
                }

                var request = CreateGenerationRequestForCell(cell);
                if (request == null)
                {
                    continue;
                }
                var managed = new IslandRuntimeEntry(request);
                managedIslands.Add(cell, managed);
            }
            PruneDistantDescriptors(currentPosition, projectedPosition);
        }

        private void AddDiscoveryCells(Vector3 centre)
        {
            if (!WorldSectionCell.TryFromWorldPosition(centre, out var centreCell)) return;
            var radius = EffectiveDiscoveryRadius;
            var cellRadius = Mathf.CeilToInt(
                radius / IslandSizeMetres) + 1;
            if (IslandGenerationRequestFactory is CoherentIslandFactory factory
                && (centreCell.Z > factory.TopCoastRow + (long)cellRadius
                    || centreCell.Z < factory.BottomCoastRow - (long)cellRadius)) return;
            var maximumDistance = radius
                + IslandSizeMetres * 0.75f;
            for (var z = -cellRadius; z <= cellRadius; z++)
            {
                for (var x = -cellRadius; x <= cellRadius; x++)
                {
                    if (!centreCell.TryOffset(x, z, out var section) || IsDesertCell(section)
                        || !section.TryGetIslandCell(out var cell)) continue;
                    var cellPosition = CellCentre(cell, centre.y);
                    if (HorizontalDistance(cellPosition, centre) <= maximumDistance)
                    {
                        discoveryScanCells.Add(cell);
                    }
                }
            }
        }

        private IslandGenerationRequest CreateGenerationRequestForCell(
            Vector2Int cell)
        {
            var request = IslandGenerationRequestFactory.CreateIslandGenerationRequest(
                cell);
            if (request == null)
            {
                return null;
            }
            ValidateGenerationRequest(request, cell);
            return request;
        }

        private void PruneDistantDescriptors(Vector3 current, Vector3 projected)
        {
            removalCells.Clear();
            var retentionRadius = EffectiveDiscoveryRadius + IslandSizeMetres * 2f;
            foreach (var pair in managedIslands)
            {
                var entry = pair.Value;
                if (entry.Queued
                    || entry.Generating
                    || (entry.Generator != null && entry.Generator.HasRuntime)
                    || DistanceToDescriptor(entry.Descriptor, current) <= retentionRadius
                    || DistanceToDescriptor(entry.Descriptor, projected) <= retentionRadius)
                {
                    continue;
                }
                removalCells.Add(pair.Key);
            }
            foreach (var cell in removalCells)
            {
                var entry = managedIslands[cell];
                DestroyGenerator(entry);
                DestroyHorizon(entry);
                managedIslands.Remove(cell);
            }
        }

        private void QueueDesiredGeneration()
        {
            foreach (var entry in managedIslands.Values)
            {
                if (IsInsideGenerationCorridor(entry, 0f)
                    && (!WantsDetailedIsland(entry) || IsPreferredResident(entry)))
                {
                    QueueGeneration(entry);
                }
            }
        }

        private void QueueGeneration(IslandRuntimeEntry entry)
        {
            if (entry == null
                || entry.Queued
                || entry.Generating
                || !NeedsGeneration(entry)
                || Time.unscaledTime < entry.RetryAfterTime)
            {
                return;
            }
            entry.Queued = true;
        }

        private void CancelObsoleteGeneration()
        {
            var urgent = SelectNextQueuedIsland();
            foreach (var entry in managedIslands.Values)
            {
                var remainsRelevant = IsInsideGenerationCorridor(
                        entry,
                        cancellationHysteresisMetres)
                    && (entry.Generating
                        ? entry.Horizon == null || KeepsDetailedIsland(entry)
                        : NeedsGeneration(entry))
                    && (!WantsDetailedIsland(entry) || IsPreferredResident(entry));
                if (entry.Queued && !remainsRelevant)
                {
                    entry.Queued = false;
                    entry.GenerationToken++;
                }
                bool preempt = entry == currentGeneration && urgent != null && ShouldPreemptGeneration(entry, urgent);
                if (entry.Generating && (!remainsRelevant || preempt
                    || (entry.Horizon != null && !KeepsDetailedIsland(entry)))
                    && entry.GenerationCancellation != null && !entry.GenerationCancellation.IsCancellationRequested)
                {
                    entry.GenerationToken++;
                    entry.GenerationCancellation?.Cancel();
                }
            }
        }

        private bool ShouldPreemptGeneration(IslandRuntimeEntry running, IslandRuntimeEntry incoming)
            => NeedsGeneration(incoming) && !IsCurrentPlayerCell(running)
                && (IsCurrentPlayerCell(incoming)
                    || NeedsImmediateDetails(incoming) && !NeedsImmediateDetails(running)
                    || WantsDetailedIsland(incoming) && !WantsDetailedIsland(running));

        private bool IsInsideGenerationCorridor(
            IslandRuntimeEntry entry,
            float hysteresis)
        {
            if (IsBeyondCoastalHorizon(entry, lastQueryPosition)) return false;
            var radius = EffectiveGenerationRadius + hysteresis;
            return DistanceFromIslandEdge(
                        DistanceToDescriptor(entry.Descriptor, lastQueryPosition),
                        entry.Descriptor) <= radius
                || DistanceFromIslandEdge(
                        DistanceToDescriptor(entry.Descriptor, projectedGenerationPosition),
                        entry.Descriptor) <= radius;
        }

        private bool HasReadyQueuedIsland()
        {
            foreach (var entry in managedIslands.Values)
            {
                if (entry.Queued && Time.unscaledTime >= entry.RetryAfterTime)
                {
                    return true;
                }
            }
            return false;
        }

        private async void ProcessGenerationQueue()
        {
            queueRunning = true;
            try
            {
                while (!destroyed)
                {
                    // Finish ranking discovery before dispatching. A completed
                    // silhouette can now need details; promote that upgrade
                    // before another distant cache miss occupies the worker.
                    QueueDesiredGeneration();
                    var entry = SelectNextQueuedIsland();
                    if (entry == null)
                    {
                        break;
                    }
                    entry.Queued = false;
                    if (!NeedsGeneration(entry)) continue;
                    var loadingDetails = WantsDetailedIsland(entry);
                    IslandGenerator generator = null;
                    if (loadingDetails)
                    {
                        if (!WantsDetailedIsland(entry)) continue;
                        if (!ReserveResidentCapacity(entry, out var releasedRuntime))
                        {
                            entry.RetryAfterTime = Time.unscaledTime + 1f;
                            continue;
                        }
                        if (releasedRuntime)
                            await System.Threading.Tasks.Task.Yield();
                        if (destroyed) break;
                        if (!WantsDetailedIsland(entry)) continue;
                        generator = EnsureGenerator(entry);
                    }
                    var request = entry.GenerationRequest;

                    var generationToken = ++entry.GenerationToken;
                    var cancellation = CancellationTokenSource.CreateLinkedTokenSource(
                        shutdown.Token);
                    entry.GenerationCancellation = cancellation;
                    entry.Generating = true;
                    currentGeneration = entry;
                    UpdateForegroundGeneration();
                    var generated = false;
                    var preparationBegan = Time.realtimeSinceStartupAsDouble;
                    try
                    {
                        if (loadingDetails)
                            generated = await generator.GenerateAsync(request, cancellation.Token,
                                installationBudgetMilliseconds, mesh =>
                                {
                                    if (!destroyed && generationToken == entry.GenerationToken
                                        && (entry.Horizon == null || request.TownRoadsRequested
                                            || request.StartingHarbourRequested))
                                        InstallHorizon(entry, mesh);
                                }, () => entry.LoadInForeground);
                        else
                        {
                            var mesh = await IslandGenerationWorker.GenerateHorizonAsync(request, cancellation.Token);
                            cancellation.Token.ThrowIfCancellationRequested();
                            if (!destroyed && generationToken == entry.GenerationToken)
                            {
                                InstallHorizon(entry, mesh);
                                generated = true;
                            }
                        }
                    }
                    catch (OperationCanceledException) { }
                    catch (Exception error) { Debug.LogException(error); }
                    var stale = generationToken != entry.GenerationToken;
                    var wasCancelled = cancellation.IsCancellationRequested;
                    entry.Generating = false;
                    entry.LoadInForeground = false;
                    entry.GenerationCancellation = null;
                    currentGeneration = null;
                    cancellation.Dispose();

                    if (stale)
                    {
                        if (generated)
                        {
                            generator?.Clear();
                            if (!loadingDetails) DestroyHorizon(entry);
                        }
                        continue;
                    }
                    if (generated)
                    {
                        if (loadingDetails)
                            observedDetailPreparationSeconds = Mathf.Max(observedDetailPreparationSeconds,
                                (float)(Time.realtimeSinceStartupAsDouble - preparationBegan));
                        if (!IsInsideGenerationCorridor(
                                entry,
                                cancellationHysteresisMetres))
                        {
                            generator?.Clear();
                            if (!loadingDetails) DestroyHorizon(entry);
                        }
                        if (hasQueryPosition)
                        {
                            UpdateResidencyAndFocus(lastQueryPosition);
                        }
                    }
                    else if (!wasCancelled && !destroyed)
                    {
                        entry.RetryAfterTime = Time.unscaledTime
                            + failedGenerationRetrySeconds;
                    }
                }
            }
            catch (OperationCanceledException)
            {
            }
            finally
            {
                currentGeneration = null;
                queueRunning = false;
            }
        }

        private static void ValidateGenerationRequest(
            IslandGenerationRequest request,
            Vector2Int expectedCell)
        {
            if (request.IslandGridPosition != expectedCell)
            {
                throw new InvalidOperationException(
                    $"{nameof(IIslandGenerationRequestFactory)} returned cell "
                    + $"{request.IslandGridPosition} while the manager requested {expectedCell}.");
            }
        }

        private IslandRuntimeEntry SelectNextQueuedIsland()
        {
            IslandRuntimeEntry selected = null;
            foreach (var entry in managedIslands.Values)
            {
                if (!entry.Queued || Time.unscaledTime < entry.RetryAfterTime) continue;
                if (selected == null || CompareGenerationPriority(entry, selected) < 0) selected = entry;
            }
            return selected;
        }

        private float GenerationPriority(IslandRuntimeEntry entry)
        {
            var currentDistance = DistanceToDescriptor(entry.Descriptor, lastQueryPosition);
            var forwardDistance = DistanceToDescriptor(
                entry.Descriptor,
                projectedGenerationPosition) * forwardPriorityMultiplier;
            return Mathf.Min(currentDistance, forwardDistance);
        }

        private IslandGenerator EnsureGenerator(IslandRuntimeEntry entry)
        {
            if (entry.Generator != null)
            {
                return entry.Generator;
            }
            var islandObject = new GameObject(
                $"Island {entry.Descriptor.WorldCell.x},{entry.Descriptor.WorldCell.y}");
            islandObject.SetActive(false);
            islandObject.transform.SetParent(transform, true);
            islandObject.transform.SetPositionAndRotation(
                new Vector3(
                    (float)entry.Descriptor.LogicalXMetres,
                    SeaLevelWorldY(),
                    (float)entry.Descriptor.LogicalZMetres),
                entry.GenerationRequest.WorldRotation);
            var generator = islandObject.AddComponent<IslandGenerator>();
            generator.Lod3DistanceMetres = Lod3DistanceMetres;
            generator.Configure(entry.GenerationRequest);
            generator.ConfigureWorldManagement(worldEnvironment);
            generator.SetStreamingTarget(null);
            entry.Generator = generator;
            islandObject.SetActive(true);
            return generator;
        }

    }
}
