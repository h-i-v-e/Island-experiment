using System;
using System.Collections.Generic;
using UnityEngine;
using UnityEngine.SceneManagement;

namespace Motu.Towns
{
    /// <summary>One per walking actor. Update while walking and clear on disable or a change of control mode.</summary>
    public sealed class TownDoorProximity
    {
        // Spread queries from characters spawned in the same frame across subsequent frames.
        private static uint sequence;
        private readonly double interval = .075 + (sequence++ % 7) * .004;
        private double nextCheck;
        private PhysicsScene scene;
        private readonly List<TownDoor> held = new List<TownDoor>(2);
        private readonly bool isNpc;

        public TownDoorProximity() { }

        public TownDoorProximity(bool isNpc) => this.isNpc = isNpc;

        // Physics queries run on the main thread. Reuse the buffers across the town's entire population.
        private static Collider[] hits = new Collider[32];
        private static readonly List<TownDoor> nearby = new List<TownDoor>(8);

        public static bool CrossesExteriorThreshold(PhysicsScene scene, Vector3 start, Vector3 end)
        {
            var centre = (start + end) * .5f + Vector3.up * .75f;
            float radius = Vector3.Distance(start, end) * .5f + 1.2f;
            int count = CollectNearby(scene, centre, radius);
            bool crosses = false;
            for (int i = 0; i < count; i++)
            {
                var hit = hits[i];
                hits[i] = null;
                if (!crosses && hit.TryGetComponent<TownDoor>(out var leaf) && leaf.isActiveAndEnabled)
                    crosses = leaf.CrossesExteriorThreshold(start, end);
            }
            return crosses;
        }

        public void Update(CharacterController actor)
        {
            if (actor == null || !actor.enabled || !actor.gameObject.activeInHierarchy)
            {
                Clear();
                return;
            }
            if (!Due()) return;
            var bounds = actor.bounds;
            var feet = new Vector3(bounds.center.x, bounds.min.y, bounds.center.z);
            Check(actor.gameObject.scene.GetPhysicsScene(), feet);
        }

        public void Update(Vector3 feetPosition)
        {
            if (Due()) Check(Physics.defaultPhysicsScene, feetPosition);
        }

        private bool Due()
        {
            double now = Time.timeAsDouble;
            if (Application.isPlaying && now < nextCheck) return false;
            nextCheck = now + interval;
            return true;
        }

        private void Check(PhysicsScene currentScene, Vector3 feet)
        {
            for (int i = held.Count - 1; i >= 0; i--)
            {
                var door = held[i];
                if (scene == currentScene && door != null && door.isActiveAndEnabled && door.IsNearThreshold(feet, isNpc, holding: true))
                {
                    if (!door.IsOpen) door.OpenForPassage();
                    continue;
                }
                Release(i);
            }
            scene = currentScene;

            // An open door's physical leaf can sit away from its sill. Include the hinge in the
            // broad phase, then use the actual closed threshold to decide who may pass.
            var centre = feet + Vector3.up * .75f;
            int count = CollectNearby(scene, centre, 3f);
            for (int i = 0; i < count; i++)
            {
                var hit = hits[i];
                hits[i] = null;
                if (!hit.TryGetComponent<TownDoor>(out var leaf) || !leaf.isActiveAndEnabled) continue;
                var door = leaf.ProximityOwner;
                if (door.isActiveAndEnabled && !held.Contains(door) && !nearby.Contains(door)) nearby.Add(door);
            }
            foreach (var door in nearby)
            {
                if (!door.IsNearThreshold(feet, isNpc, holding: false)) continue;
                held.Add(door);
                door.Enter(this);
            }
            nearby.Clear();
        }

        private static int CollectNearby(PhysicsScene scene, Vector3 centre, float radius)
        {
            int count = scene.OverlapSphere(centre, radius, hits, Physics.AllLayers, QueryTriggerInteraction.Ignore);
            while (count == hits.Length)
            {
                Array.Resize(ref hits, hits.Length * 2);
                count = scene.OverlapSphere(centre, radius, hits, Physics.AllLayers, QueryTriggerInteraction.Ignore);
            }
            return count;
        }

        public void Clear()
        {
            for (int i = held.Count - 1; i >= 0; i--) Release(i);
            nextCheck = 0;
        }

        private void Release(int index)
        {
            var door = held[index];
            held.RemoveAt(index);
            if (door != null) door.Leave(this);
        }

        internal void Forget(TownDoor door) => held.Remove(door);
    }
}
