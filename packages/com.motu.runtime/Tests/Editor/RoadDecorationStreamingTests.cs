using System;
using System.Collections;
using Motu.Streaming;
using Motu.Towns;
using NUnit.Framework;
using UnityEngine;
using UnityEngine.TestTools;
using Object = UnityEngine.Object;

namespace Motu.Tests
{
    public sealed class RoadDecorationStreamingTests
    {
        private const ulong TownSeed = 0x123456780000002aUL;
        private static readonly Vector2Int Owner = new(16, 48);
        private GameObject host, prefab;
        private TerrainTileStreamer streamer;
        private TownRoadDecorationVariant[] variants;

        private void CreateStreamer()
        {
            host = new GameObject("Island terrain");
            streamer = host.AddComponent<TerrainTileStreamer>();
            streamer.worldSize = 1000f;
            prefab = new GameObject("Cart");
            prefab.AddComponent<BoxCollider>();
            variants = new[] { new TownRoadDecorationVariant(prefab, Quaternion.Euler(0, 30, 0),
                new Vector3(2, 3, 4), .5f) };
        }

        [TearDown]
        public void TearDown()
        {
            if (streamer != null) streamer.Dispose();
            if (host != null) Object.DestroyImmediate(host);
            if (prefab != null) Object.DestroyImmediate(prefab);
        }

        [Test]
        public void SharedEdgeMarkerFollowsOnlyItsPublishedTileAndTheIslandTransform()
        {
            CreateStreamer();
            streamer.InstallRoadDecorations(new[] { Marker() }, variants, TownSeed);
            streamer.PublishLod0Group(Owner + Vector2Int.left, Group());
            streamer.PublishLod0Group(Owner, Group(withTile: false));
            var pending = Group();
            streamer.pendingTransitionGroups.Add(pending);
            Assert.That(host.GetComponentsInChildren<BoxCollider>(true), Is.Empty);

            var empty = streamer.PublishLod0Group(Owner, pending);
            TerrainTileStreamer.DestroyGroup(empty);
            var colliders = host.GetComponentsInChildren<BoxCollider>(true);
            Assert.That(colliders, Has.Length.EqualTo(1));
            var prop = colliders[0].transform;
            Assert.That(prop.parent, Is.EqualTo(pending.tiles[0].gameObject.transform));
            Assert.That(prop.gameObject.activeInHierarchy, Is.True);
            var expected = new Vector3(-250, 4.25f, 250);
            Assert.That(prop.localPosition, Is.EqualTo(expected));
            Assert.That(prop.localScale, Is.EqualTo(new Vector3(1, 1.5f, 2)));
            Assert.That(Quaternion.Angle(prop.localRotation, Quaternion.Euler(0, 120, 0)), Is.LessThan(.05f));

            host.transform.SetPositionAndRotation(new Vector3(501, 4, -903), Quaternion.Euler(0, 180, 0));
            Assert.That(Vector3.Distance(prop.position, host.transform.TransformPoint(expected)), Is.LessThan(.001f));
        }

        [Test]
        public void ReplacementInterruptionFocusClearAndDisposeReturnTheSameRental()
        {
            CreateStreamer();
            var shared = TownDecorationPool.Acquire(host.scene);
            try
            {
                streamer.InstallRoadDecorations(new[] { Marker() }, variants, TownSeed);
                var first = Group();
                streamer.PublishLod0Group(Owner, first);
                var original = first.root.GetComponentInChildren<BoxCollider>();
                var next = Group();
                Assert.That(streamer.PublishLod0Group(Owner, next), Is.SameAs(first));
                Assert.That(first.root.GetComponentsInChildren<BoxCollider>(true), Is.Empty);
                TerrainTileStreamer.DestroyGroup(first);
                Assert.That(next.root.GetComponentInChildren<BoxCollider>(), Is.SameAs(original));

                var abandoned = Group();
                streamer.pendingTransitionGroups.Add(abandoned);
                streamer.ClearPlayerFocus();
                Assert.That(abandoned.root == null, Is.True);
                Assert.That(host.GetComponentsInChildren<BoxCollider>(true), Is.Empty);
                Assert.That(original.gameObject.activeSelf, Is.False);

                var revisited = Group();
                streamer.PublishLod0Group(Owner, revisited);
                Assert.That(revisited.root.GetComponentInChildren<BoxCollider>(), Is.SameAs(original));
                streamer.Dispose();
                var rental = shared.Rent(prefab);
                Assert.That(rental, Is.SameAs(original.gameObject));
                Assert.That(rental.activeSelf, Is.False);
                shared.Return(prefab, rental);
            }
            finally { shared.Release(); }
        }

        [Test]
        public void MarkerSeedsAreAppliedBeforeActivationOnEachPooledMount()
        {
            CreateStreamer();
            prefab.AddComponent<TownDecorationSeedProbe>();
            var secondMarker = Marker();
            secondMarker.id = "cart-B";
            streamer.InstallRoadDecorations(new[] { Marker(), secondMarker }, variants, TownSeed);

            var first = Group();
            streamer.PublishLod0Group(Owner, first);
            var initial = first.root.GetComponentsInChildren<TownDecorationSeedProbe>();
            Assert.That(initial, Has.Length.EqualTo(2));
            var firstSeeds = initial[0].Seeds;
            var secondSeeds = initial[1].Seeds;
            Assert.That(secondSeeds.root, Is.EqualTo(firstSeeds.root));
            Assert.That(secondSeeds.local, Is.Not.EqualTo(firstSeeds.local));
            foreach (var probe in initial)
            {
                Assert.That(probe.SeedCountAtEnable, Is.EqualTo(1));
                Assert.That(probe.SeededWhileActive, Is.False);
            }

            var replacement = Group();
            TerrainTileStreamer.DestroyGroup(streamer.PublishLod0Group(Owner, replacement));
            var reused = replacement.root.GetComponentsInChildren<TownDecorationSeedProbe>();
            Assert.That(reused, Is.EquivalentTo(initial));
            Assert.That(reused[0].Seeds, Is.EqualTo(firstSeeds));
            Assert.That(reused[1].Seeds, Is.EqualTo(secondSeeds));
            foreach (var probe in reused)
            {
                Assert.That(probe.SeedCountAtEnable, Is.EqualTo(2));
                Assert.That(probe.SeededWhileActive, Is.False);
            }
        }

        [UnityTest]
        public IEnumerator DestroyingTheTerrainHierarchyReturnsRentalsToOtherSceneOwners()
        {
            yield return new EnterPlayMode();
            CreateStreamer();
            var shared = TownDecorationPool.Acquire(host.scene);
            try
            {
                streamer.InstallRoadDecorations(new[] { Marker() }, variants, TownSeed);
                var tile = Group();
                streamer.PublishLod0Group(Owner, tile);
                var prop = tile.root.GetComponentInChildren<BoxCollider>().gameObject;
                Object.Destroy(host);
                yield return null;
                Assert.That(host == null, Is.True);
                var rental = shared.Rent(prefab);
                Assert.That(rental, Is.SameAs(prop));
                shared.Return(prefab, rental);
            }
            finally { shared.Release(); }
            yield return new ExitPlayMode();
        }

        [Test]
        public void InvalidOrDuplicateMarkersDoNotPartiallyInstall()
        {
            CreateStreamer();
            var invalid = Marker();
            invalid.forward[0] = float.NaN;
            Assert.Throws<InvalidOperationException>(() => streamer.InstallRoadDecorations(
                new[] { Marker(), invalid }, variants, TownSeed));
            Assert.Throws<InvalidOperationException>(() => streamer.InstallRoadDecorations(
                new[] { Marker(), Marker() }, variants, TownSeed));
            streamer.PublishLod0Group(Owner, Group());
            Assert.That(host.GetComponentsInChildren<BoxCollider>(true), Is.Empty);
        }

        [Test]
        public void TiltingAPropUsesItsGroundAnchorToChooseTheTile()
        {
            CreateStreamer();
            var marker = Marker();
            var up = new Vector3(-.12f, 1f, .08f).normalized;
            var forward = Vector3.ProjectOnPlane(Vector3.right, up).normalized;
            marker.up = new[] { up.x, up.z, up.y };
            marker.forward = new[] { forward.x, forward.z, forward.y };
            streamer.InstallRoadDecorations(new[] { marker }, variants, TownSeed);
            var neighbour = Group();
            streamer.PublishLod0Group(Owner + Vector2Int.left, neighbour);
            Assert.That(neighbour.root.GetComponentsInChildren<BoxCollider>(), Is.Empty);

            var owner = Group();
            streamer.PublishLod0Group(Owner, owner);
            var prop = owner.root.GetComponentInChildren<BoxCollider>().transform;
            var ground = new Vector3(-250, 4, 250);
            Assert.That(Vector3.Distance(prop.localPosition, ground + up * .25f), Is.LessThan(.001f));
            var mount = prop.localRotation * Quaternion.Inverse(variants[0].RotationOffset);
            Assert.That(Vector3.Dot(mount * Vector3.up, up), Is.GreaterThan(.999f));
            Assert.That(Vector3.Dot(mount * Vector3.forward, forward), Is.GreaterThan(.999f));
        }

        private static TownRoadDecorationMarker Marker() => new()
        {
            id = "cart-A", position = new[] { 500f, 1500f, 8f }, forward = new[] { 1f, 0f }, prefab_index = 0,
        };

        private TerrainTileStreamer.TileGroup Group(bool withTile = true)
        {
            var root = new GameObject("LOD 0 group");
            root.SetActive(false);
            root.transform.SetParent(host.transform, false);
            var tiles = new TerrainTileStreamer.Tile[1];
            if (withTile)
            {
                var tile = new GameObject("LOD 0 tile");
                tile.transform.SetParent(root.transform, false);
                tiles[0] = new TerrainTileStreamer.Tile(tile, null);
            }
            return new TerrainTileStreamer.TileGroup(root, tiles, 0);
        }
    }
}
