using System.Collections;
using System.Collections.Generic;
using UnityEngine;

namespace Motu.Towns
{
    /// <summary>A hinged door with a stationary threshold and an optional second leaf.</summary>
    public sealed class TownDoor : MonoBehaviour
    {
        [SerializeField] private float closedDegrees, swingDegrees;
        [SerializeField] private string doorId;
        [SerializeField] private bool isOpen;
        [SerializeField] private bool exterior;
        [Tooltip("Only NPCs can open or hold this door by approaching it.")]
        [SerializeField] private bool npcOnly;
        [SerializeField] private TownDoor pairedLeaf;
        [Tooltip("Travel time in seconds. At zero, proximity uses a half-second swing and Toggle is immediate. SetOpen always snaps to its requested pose.")]
        [SerializeField, Min(0f)] private float swingSeconds;
        private Coroutine swing;
        private TownDoor proximityOwner;
        private List<TownDoorProximity> occupants;
        private Bounds? leafBounds;
        public bool IsOpen => isOpen;
        public bool IsExterior => exterior;
        public string DoorId => doorId;

        internal void Initialize(TownDoorData data)
        {
            doorId = data.id;
            exterior = data.exterior;
            closedDegrees = -data.closed_angle * Mathf.Rad2Deg;
            swingDegrees = -data.swing_angle * Mathf.Rad2Deg;
            SetOpen(false);
        }

        public void Toggle() => TravelTo(!isOpen, swingSeconds);

        private void TravelTo(bool open, float duration)
        {
            if (isOpen == open) return;
            var moving = MovingLeaf;
            if (moving != null)
            {
                moving.SetTarget(open);
                return;
            }
            if (duration <= 0f || !Application.isPlaying || !isActiveAndEnabled)
            {
                SetOpen(open);
                return;
            }

            float start = isOpen ? 1f : 0f;
            SetTarget(open);
            swing = StartCoroutine(Swing(start, duration));
        }

        private TownDoor MovingLeaf => swing != null ? this
            : pairedLeaf != null && pairedLeaf.swing != null ? pairedLeaf : null;

        // Loading a door or explicitly restoring its state always places the hinges immediately.
        public void SetOpen(bool open)
        {
            var moving = MovingLeaf;
            bool changed = isOpen != open || moving != null || (pairedLeaf != null && pairedLeaf.isOpen != open);
            if (moving != null)
            {
                moving.StopCoroutine(moving.swing);
                moving.swing = null;
            }
            SetTarget(open);
            SetPose(open ? 1f : 0f);
            if (changed && (isActiveAndEnabled || pairedLeaf != null && pairedLeaf.isActiveAndEnabled))
                Physics.SyncTransforms();
        }

        private void SetTarget(bool open)
        {
            isOpen = open;
            if (pairedLeaf != null) pairedLeaf.isOpen = open;
        }

        private IEnumerator Swing(float fraction, float duration)
        {
            float speed = isOpen ? 1f : -1f;
            while (true)
            {
                yield return null;
                float step = Time.deltaTime / duration;
                if (step <= 0f) continue;
                float destination = isOpen ? 1f : 0f;
                if (fraction == destination) break;
                // Brake before reversing a leaf still travelling in the other direction.
                speed = Mathf.MoveTowards(speed, isOpen ? 1f : -1f, 12f * step);
                fraction = Mathf.Clamp01(fraction + speed * step);
                SetPose(Mathf.SmoothStep(0f, 1f, fraction));
                Physics.SyncTransforms();
                if (fraction == destination) break;
            }
            swing = null;
        }

        private void SetPose(float fraction)
        {
            RotateLeaf(fraction);
            if (pairedLeaf != null) pairedLeaf.RotateLeaf(fraction);
        }

        private void RotateLeaf(float fraction) =>
            transform.localRotation = Quaternion.Euler(0f, closedDegrees + swingDegrees * fraction, 0f);

        internal TownDoor ProximityOwner
        {
            get
            {
                if (proximityOwner != null) return proximityOwner;
                // Native church entrances and older baked prefabs identify their pair by recipe ID.
                if (pairedLeaf == null && transform.parent != null &&
                    (doorId == "entrance-left" || doorId == "entrance-right"))
                {
                    string otherId = doorId == "entrance-left" ? "entrance-right" : "entrance-left";
                    foreach (Transform sibling in transform.parent)
                    {
                        if (!sibling.TryGetComponent<TownDoor>(out var other) || other.doorId != otherId) continue;
                        pairedLeaf = other;
                        other.pairedLeaf = this;
                        break;
                    }
                }
                proximityOwner = this;
                if (pairedLeaf != null) pairedLeaf.proximityOwner = this;
                return this;
            }
        }

        internal bool IsNearThreshold(Vector3 feet, bool isNpc, bool holding)
        {
            if (!isNpc && (npcOnly || (pairedLeaf != null && pairedLeaf.npcOnly))) return false;
            return NearLeaf(feet, holding) || (pairedLeaf != null && pairedLeaf.NearLeaf(feet, holding));
        }

        private bool NearLeaf(Vector3 feet, bool holding)
        {
            if (!TryGetClosedFrame(out var frame, out var box)) return false;
            var local = frame.inverse.MultiplyPoint3x4(feet);
            float height = Mathf.Abs(local.y - box.min.y) * frame.MultiplyVector(Vector3.up).magnitude;
            float side = (Mathf.Abs(local.x - box.center.x) - box.extents.x) * frame.MultiplyVector(Vector3.right).magnitude;
            float depth = (Mathf.Abs(local.z - box.center.z) - box.extents.z) * frame.MultiplyVector(Vector3.forward).magnitude;
            return height <= (holding ? 1.05f : .80f)
                && side <= (holding ? .70f : .40f)
                && depth <= (holding ? 2.15f : 1.65f);
        }

        internal bool CrossesExteriorThreshold(Vector3 start, Vector3 end)
        {
            if (!exterior || !TryGetClosedFrame(out var frame, out var box)) return false;
            var worldToFrame = frame.inverse;
            var from = worldToFrame.MultiplyPoint3x4(start);
            var to = worldToFrame.MultiplyPoint3x4(end);
            float fromDepth = from.z - box.center.z;
            float toDepth = to.z - box.center.z;
            if (Mathf.Abs(fromDepth - toDepth) < .001f || fromDepth * toDepth > 0f) return false;
            var crossing = Vector3.Lerp(from, to, fromDepth / (fromDepth - toDepth));
            float widthError = (Mathf.Abs(crossing.x - box.center.x) - box.extents.x)
                * frame.MultiplyVector(Vector3.right).magnitude;
            float heightError = Mathf.Abs(crossing.y - box.min.y) * frame.MultiplyVector(Vector3.up).magnitude;
            // Paired leaves have a small seam between their closed collision boxes.
            return widthError <= .05f && heightError <= .4f;
        }

        private bool TryGetClosedFrame(out Matrix4x4 frame, out Bounds box)
        {
            frame = default;
            box = default;
            if (!leafBounds.HasValue)
            {
                var sections = GetComponents<BoxCollider>();
                if (sections.Length == 0) return false;
                var bounds = new Bounds(sections[0].center, sections[0].size);
                for (int i = 1; i < sections.Length; i++)
                    bounds.Encapsulate(new Bounds(sections[i].center, sections[i].size));
                leafBounds = bounds;
            }

            // The threshold stays in the closed frame as the leaf rotates.
            frame = Matrix4x4.TRS(transform.localPosition, Quaternion.Euler(0f, closedDegrees, 0f), transform.localScale);
            if (transform.parent != null) frame = transform.parent.localToWorldMatrix * frame;
            box = leafBounds.Value;
            return true;
        }

        internal void Enter(TownDoorProximity actor)
        {
            occupants ??= new List<TownDoorProximity>(2);
            occupants.Add(actor);
            OpenForPassage();
        }

        internal void OpenForPassage() => TravelTo(true, AutomaticSwingSeconds);

        internal void Leave(TownDoorProximity actor)
        {
            if (occupants.Remove(actor) && occupants.Count == 0)
                TravelTo(false, AutomaticSwingSeconds);
        }

        private float AutomaticSwingSeconds => swingSeconds > 0f ? swingSeconds : .5f;

        private void OnDisable()
        {
            var owner = proximityOwner;
            if (owner != null && owner.occupants != null && owner.occupants.Count > 0)
            {
                foreach (var actor in owner.occupants) actor.Forget(owner);
                owner.occupants.Clear();
                owner.SetOpen(false);
            }
            else if (MovingLeaf != null) SetOpen(isOpen);
        }
    }
}
