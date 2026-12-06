using System.Collections;
using Motu.Towns;
using NUnit.Framework;
using UnityEditor;
using UnityEngine;
using UnityEngine.TestTools;

namespace Motu.Tests
{
    public sealed class TownDoorProximityTests
    {
        [Test]
        public void OnlyNpcsCanOpenOrHoldARestrictedDoor()
        {
            var root = new GameObject("Companionway");
            var player = new TownDoorProximity();
            var firstNpc = new TownDoorProximity(isNpc: true);
            var secondNpc = new TownDoorProximity(isNpc: true);
            try
            {
                var door = AddDoor(root.transform, "hold", 0f, 0f, 1f);
                var serialized = new SerializedObject(door);
                serialized.FindProperty("npcOnly").boolValue = true;
                serialized.ApplyModifiedPropertiesWithoutUndo();
                Physics.SyncTransforms();

                var landing = new Vector3(.5f, 0f, -1f);
                var recess = new Vector3(.5f, 0f, 1f);
                player.Update(landing);
                Assert.That(door.IsOpen, Is.False);
                player.Update(recess);
                Assert.That(door.IsOpen, Is.False);

                firstNpc.Update(landing);
                Assert.That(door.IsOpen, Is.True);
                secondNpc.Update(recess);
                player.Update(recess);
                firstNpc.Clear();
                Assert.That(door.IsOpen, Is.True);
                secondNpc.Update(Vector3.forward * 5f);
                Assert.That(door.IsOpen, Is.False);
                player.Update(landing);
                Assert.That(door.IsOpen, Is.False);
            }
            finally
            {
                player.Clear();
                firstNpc.Clear();
                secondNpc.Clear();
                Object.DestroyImmediate(root);
            }
        }

        [Test]
        public void BothApproachesHoldBothChurchLeavesUntilLastVisitorLeaves()
        {
            var building = new GameObject("Church");
            var first = new TownDoorProximity();
            var second = new TownDoorProximity();
            try
            {
                var left = AddDoor(building.transform, "entrance-left", -1.2f, 0f, 1.2f);
                var right = AddDoor(building.transform, "entrance-right", 1.2f, 0f, 1.2f, Mathf.PI);
                // The native arched doors use several narrow collision sections on each hinge.
                left.GetComponent<BoxCollider>().size = new Vector3(.2f, 2f, .06f);
                left.GetComponent<BoxCollider>().center = new Vector3(.1f, 1f, 0f);
                var inner = left.gameObject.AddComponent<BoxCollider>();
                inner.center = new Vector3(.7f, 1f, 0f);
                inner.size = new Vector3(1f, 2f, .06f);
                // Towns may have enough nearby building or decoration boxes to fill the first query buffer.
                for (int i = 0; i < 75; i++) building.AddComponent<BoxCollider>();
                Physics.SyncTransforms();

                first.Update(new Vector3(-.45f, 0f, -1.8f));
                Assert.That(left.IsOpen || right.IsOpen, Is.False);
                first.Update(new Vector3(-.45f, 0f, -1.5f));
                Assert.That(left.IsOpen && right.IsOpen, Is.True);
                second.Update(new Vector3(1f, 0f, 1.5f));
                first.Clear();
                Assert.That(left.IsOpen && right.IsOpen, Is.True);

                left.SetOpen(false);
                second.Update(new Vector3(1f, 0f, 2f));
                Assert.That(left.IsOpen, Is.True, "A visitor in the exit margin keeps a restored door open.");
                second.Update(new Vector3(1f, 0f, 2.4f));
                Assert.That(left.IsOpen || right.IsOpen, Is.False);
                second.Update(new Vector3(1f, 0f, 2.0f));
                Assert.That(left.IsOpen, Is.False, "The exit margin cannot acquire a closed door.");
                second.Update(new Vector3(1f, 0f, .5f));
                Assert.That(left.IsOpen && right.IsOpen, Is.True);
            }
            finally
            {
                first.Clear();
                second.Clear();
                Object.DestroyImmediate(building);
            }
        }

        [Test]
        public void ScaledMovingDeckUsesTheClosedSillAndChecksEachDeckSeparately()
        {
            var ship = new GameObject("Cabin");
            var actor = new TownDoorProximity();
            try
            {
                ship.transform.localScale = Vector3.one * 1.4f;
                var hold = AddDoor(ship.transform, "hold", 0f, 0f, 1f);
                var cabin = AddDoor(ship.transform, "cabin", 0f, 1.7f, 1f);
                void MoveShip(float x, float yaw)
                {
                    ship.transform.SetPositionAndRotation(new Vector3(x, 4f, -15f), Quaternion.Euler(6f, yaw, -12f));
                    Physics.SyncTransforms();
                }
                void Stand(float x, float y, float z) => actor.Update(ship.transform.TransformPoint(x, y, z));

                MoveShip(10f, 35f);
                Stand(1.5f, 1.7f, -.25f);
                Assert.That(cabin.IsOpen, Is.False, "A person walking beside the wall is outside the threshold.");
                Stand(.5f, 1.7f, -.8f);
                Assert.That(cabin.IsOpen && !hold.IsOpen, Is.True);
                MoveShip(75f, -95f);
                Stand(.5f, 1.7f, 1.35f);
                Assert.That(cabin.IsOpen && !hold.IsOpen, Is.True);
                Stand(.5f, 0f, .7f);
                Assert.That(!cabin.IsOpen && hold.IsOpen, Is.True);
                actor.Clear();
                Assert.That(hold.IsOpen, Is.False);
            }
            finally
            {
                actor.Clear();
                Object.DestroyImmediate(ship);
            }
        }

        [UnityTest, Timeout(60000)]
        public IEnumerator UnconfiguredTownDoorAnimatesOnApproachAndActorDisableReleasesIt()
        {
            yield return new EnterPlayMode();
            var building = new GameObject("Town");
            var walker = new GameObject("Walking actor");
            var actor = new TownDoorProximity();
            float oldStep = Time.captureDeltaTime;
            try
            {
                Time.captureDeltaTime = 1f / 60f;
                var door = AddDoor(building.transform, "entrance", 0f, 0f, 1f);
                var controller = walker.AddComponent<CharacterController>();
                controller.center = Vector3.up;
                walker.transform.position = new Vector3(.5f, 0f, -1.4f);
                Physics.SyncTransforms();
                actor.Update(controller);
                Assert.That(door.IsOpen, Is.True);
                float Angle() => Quaternion.Angle(Quaternion.identity, door.transform.localRotation);
                Assert.That(Angle(), Is.EqualTo(0f));
                double until = Time.timeAsDouble + .22f;
                while (Time.timeAsDouble < until) yield return null;
                Assert.That(Angle(), Is.InRange(12f, 72f));
                controller.enabled = false;
                actor.Update(controller);
                Assert.That(door.IsOpen, Is.False);
                until = Time.timeAsDouble + .65f;
                while (Time.timeAsDouble < until) yield return null;
                Assert.That(Angle(), Is.LessThan(.01f));
                controller.enabled = true;
                actor.Update(controller);
                Assert.That(door.IsOpen, Is.True);
                building.SetActive(false);
                Assert.That(door.IsOpen, Is.False, "Hiding a cabin forgets all occupants and shuts the door immediately.");
                building.SetActive(true);
                until = Time.timeAsDouble + .12f;
                while (Time.timeAsDouble < until) yield return null;
                actor.Update(controller);
                Assert.That(door.IsOpen, Is.True, "The returning actor reacquires the re-enabled door.");
            }
            finally
            {
                actor.Clear();
                Time.captureDeltaTime = oldStep;
                Object.DestroyImmediate(walker);
                Object.DestroyImmediate(building);
            }
            yield return new ExitPlayMode();
        }

        private static TownDoor AddDoor(Transform root, string id, float x, float y, float width, float closedAngle = 0f)
        {
            var hinge = new GameObject("Door " + id);
            hinge.transform.SetParent(root, false);
            hinge.transform.localPosition = new Vector3(x, y, 0f);
            var door = hinge.AddComponent<TownDoor>();
            door.Initialize(new TownDoorData { id = id, swing_angle = Mathf.PI * .5f, closed_angle = closedAngle });
            var box = hinge.AddComponent<BoxCollider>();
            box.center = new Vector3(width * .5f, 1f, 0f);
            box.size = new Vector3(width, 2f, .06f);
            return door;
        }
    }
}
