using System;
using Motu.World;
using UnityEngine;
using UnityEngine.Rendering;

namespace Motu.Rendering
{
    [DisallowMultipleComponent]
    public sealed class OceanHullSpray : MonoBehaviour
    {
        [SerializeField] private OceanSurfaceController ocean;
        [Tooltip("Ship physics body, including a body detached from the visual hull at launch. Supplies motion for sample reuse and inherited spray velocity. When empty, uses a parent Rigidbody.")]
        [SerializeField] private Rigidbody body;
        [SerializeField] private Material sprayMaterial;
        [Tooltip("Closed waterline in ship-local coordinates, ordered around the authored waterline normal. Do not repeat the first point.")]
        [SerializeField] private Vector3[] waterline = Array.Empty<Vector3>();
        [SerializeField, HideInInspector] private Vector3 waterlineUp = Vector3.up;
        [Min(.1f)] [SerializeField] private float sampleSpacing = 1f;
        [Range(8, OceanSurfaceSampler.MaximumCount)] [SerializeField] private int maximumSamples = 256;
        [Min(0)] [SerializeField] private float velocityPerMetre = 6f;
        [Min(0)] [SerializeField] private float maximumSpeed = 18f;
        [Range(0, 90)] [SerializeField] private float launchAngle = 65f;
        [Range(0, 30)] [SerializeField] private float directionSpread = 12f;
        [Header("Water over gunwales")]
        [Tooltip("Follow the sampled wave up the hull. Above the gunwale, emit inward at the unclamped crest height, vertically above the rail, so the falling spray covers the clipped water edge.")]
        [SerializeField] private bool gunwaleOverflow;
        [Tooltip("Fallback rise above the authored waterline, along hull-up, in ship-local metres. Used when no individual profile is configured.")]
        [InspectorName("Default Gunwale Height")]
        [Min(0)] [SerializeField] private float gunwaleHeight = 4.2f;
        [Tooltip("Individual rise above each corresponding waterline point, along hull-up, in ship-local metres. The limit interpolates along each edge, including the closing edge.")]
        [SerializeField] private float[] gunwaleHeights = Array.Empty<float>();
        [Tooltip("Over-deck jet angle above the ship's deck plane. Gravity then brings the water onto the deck.")]
        [Range(-45, 45)] [SerializeField] private float inwardLaunchAngle = 10f;
        [Header("Emission")]
        [Tooltip("Suppress particles aft of this ship-local Z. The full waterline is still sampled for hull audio.")]
        [SerializeField] private float minimumEmissionZ = float.NegativeInfinity;
        [Tooltip("Particles per second, per metre of waterline, per metre of wave penetration.")]
        [Min(0)] [SerializeField] private float emissionDensity = 24f;
        [Min(1)] [SerializeField] private int maximumEmissionRate = 1500;
        [Min(1)] [SerializeField] private int maximumParticles = 2500;
        [Min(.01f)] [SerializeField] private float lifetime = .9f;
        [Min(.001f)] [SerializeField] private float particleSize = .12f;
        [Tooltip("Additional spray strength per m/s of water closing on the hull. Zero uses only the absolute world-space height gap.")]
        [Min(0)] [SerializeField] private float relativeVelocityInfluence = .25f;
        [Min(.01f)] [SerializeField] private float maximumSampleTravel = 1f;
        [Min(.01f)] [SerializeField] private float maximumSampleAge = .2f;

        private OceanSurfaceSampler sampler;
        private ParticleSystem particles;
        private ParticleSystemRenderer particleRenderer;
        private Vector3[] worldPoints, waveVelocities;
        private float[] depths, waveScales, sampleConfidences, strengthMultipliers, fractions;
        private bool[] valid;
        private WetSegment[] segments;
        private float nextOceanSearch;
        private float emissionBudget;
        private int firstSegment;
        private int sampledFrame = -1;

        public float SampleSpacing => sampleSpacing;
        public int MaximumSamples => maximumSamples;
        public int SampleCount => waterline.Length;
        internal ParticleSystem Particles => particles;
        public bool HasGunwaleProfile => gunwaleHeights != null && gunwaleHeights.Length == waterline.Length && waterline.Length > 0;
        public float GetGunwaleHeight(int index)
        {
            if (index < 0 || index >= waterline.Length) throw new ArgumentOutOfRangeException(nameof(index));
            return Mathf.Max(0, HasGunwaleProfile ? gunwaleHeights[index] : gunwaleHeight);
        }
        internal float GunwaleHeightAlongEdge(int index, float t) =>
            Mathf.Lerp(GetGunwaleHeight(index), GetGunwaleHeight((index + 1) % waterline.Length), t);

        /// <summary>Fresh waterline data shared with hull effects, without another GPU query.</summary>
        public bool TryGetWaterlineSurface(int index, out Vector3 position, out float depth, out Vector3 waterVelocity)
            => TryGetWaterlineSurface(index, out position, out depth, out waterVelocity, out _);

        /// <summary>Includes the local island-shelter wave fraction used by the sampled surface.</summary>
        public bool TryGetWaterlineSurface(int index, out Vector3 position, out float depth,
            out Vector3 waterVelocity, out float waveScale)
        {
            position = waterVelocity = default;
            depth = waveScale = 0f;
            if (!isActiveAndEnabled || sampledFrame != Time.frameCount || valid == null
                || index < 0 || index >= valid.Length || !valid[index]) return false;
            position = worldPoints[index];
            depth = depths[index];
            waterVelocity = waveVelocities[index];
            waveScale = waveScales[index];
            return true;
        }

        public void SetWaterline(Vector3[] points, Material material)
        {
            waterline = (Vector3[])points.Clone();
            sprayMaterial = material;
            waterlineUp = transform.InverseTransformDirection(Vector3.up);
            ReleaseSampler();
        }

        private void OnEnable()
        {
            if (body == null) body = GetComponentInParent<Rigidbody>();
            if (particles != null) particles.Play();
        }

        private void LateUpdate()
        {
            if (ocean == null && Time.unscaledTime >= nextOceanSearch)
            {
                ocean = FindAnyObjectByType<OceanSurfaceController>();
                nextOceanSearch = Time.unscaledTime + 1f;
            }
            if (waterline == null || waterline.Length < 3 || waterline.Length > OceanSurfaceSampler.MaximumCount || ocean == null
                || !ocean.isActiveAndEnabled || ocean.SurfaceMaterial == null || sprayMaterial == null)
            { ResetEmission(); return; }
            if (sampler == null || sampler.Count != waterline.Length)
            {
                ReleaseSampler();
                try { sampler = new OceanSurfaceSampler(waterline.Length, includeVelocity: true); }
                catch (NotSupportedException error) { Debug.LogError(error.Message, this); enabled = false; return; }
                worldPoints = new Vector3[waterline.Length];
                depths = new float[waterline.Length];
                waveScales = new float[waterline.Length];
                sampleConfidences = new float[waterline.Length];
                waveVelocities = new Vector3[waterline.Length];
                strengthMultipliers = new float[waterline.Length];
                fractions = new float[waterline.Length];
                valid = new bool[waterline.Length];
                segments = new WetSegment[waterline.Length];
            }
            if (particles == null) CreateParticles();
            var main = particles.main;
            if (main.maxParticles != maximumParticles)
            {
                // Unity limits future emission but does not trim live particles
                // when the inspector budget is lowered. Retain only the new cap.
                if (particles.particleCount > maximumParticles)
                {
                    var retained = new ParticleSystem.Particle[maximumParticles];
                    var count = particles.GetParticles(retained);
                    particles.SetParticles(retained, count);
                }
                main.maxParticles = maximumParticles;
            }
            particleRenderer.sharedMaterial = sprayMaterial;
            var dt = Mathf.Min(Time.deltaTime, .05f);
            // Bridge delayed GPU frames, then fade spray instead of cutting the
            // entire closed loop off. Keep both the age and teleport guards.
            SampleWindow(maximumSampleAge, Time.smoothDeltaTime, out var hold, out var fade);
            for (var i = 0; i < waterline.Length; i++)
            {
                var point = transform.TransformPoint(waterline[i]);
                worldPoints[i] = point;
                float age = sampler.SampleAge(i);
                float travel = OceanSurfaceSampler.MotionTravelAllowance(maximumSampleTravel,
                    body != null ? body.GetPointVelocity(point) : Vector3.zero, age, fade);
                valid[i] = sampler.TryGetSurface(i, point, travel,
                    out var height, out waveVelocities[i], out waveScales[i], out sampleConfidences[i], hold, fade);
                depths[i] = valid[i] ? height - point.y : 0;
            }
            sampledFrame = Time.frameCount;
            EmitSegments(dt);
            sampler.Submit(ocean, worldPoints);
        }

        private void EmitSegments(float dt)
        {
            var up = transform.TransformDirection(waterlineUp);
            var surfaceHeight = ocean != null && ocean.SurfaceTransform != null
                ? ocean.SurfaceTransform.position.y : 0f;
            var demand = 0f;
            for (var i = 0; i < worldPoints.Length; i++)
            {
                var j = (i + 1) % worldPoints.Length;
                segments[i] = GetEmissionSegment(i, j);
                if (segments[i].Integral <= 0)
                {
                    fractions[i] = 0;
                    continue;
                }
                var tangent = (worldPoints[j] - worldPoints[i]).normalized;
                var outward = Vector3.Cross(up, tangent).normalized;
                var shipVelocity = body != null ? body.GetPointVelocity((worldPoints[i] + worldPoints[j]) * .5f) : Vector3.zero;
                var waveVelocity = (waveVelocities[i] + waveVelocities[j]) * .5f;
                strengthMultipliers[i] = StrengthMultiplier(shipVelocity, waveVelocity, outward, relativeVelocityInfluence)
                    * Mathf.Min(sampleConfidences[i], sampleConfidences[j]);
                demand += segments[i].Integral * strengthMultipliers[i];
            }
            // Keep at most one short frame's credit, so neither GPU delays nor
            // particle limits accumulate a burst. The budget also bounds rounding.
            emissionBudget = Mathf.Min(maximumEmissionRate * .05f + 1, emissionBudget + maximumEmissionRate * dt);
            var available = Mathf.Min(Mathf.FloorToInt(emissionBudget), Mathf.Max(0, maximumParticles - particles.particleCount));
            var expected = demand * emissionDensity * dt;
            var scale = expected > 0 ? Mathf.Min(1, Mathf.Min(maximumEmissionRate * dt, available) / expected) : 0;
            for (var offset = 0; offset < worldPoints.Length; offset++)
            {
                var i = (firstSegment + offset) % worldPoints.Length;
                var segment = segments[i];
                if (segment.Integral <= 0) continue;
                var total = fractions[i] + segment.Integral * strengthMultipliers[i] * emissionDensity * dt * scale;
                var count = Mathf.FloorToInt(total);
                fractions[i] = total - count; // Discard blocked whole particles, never catch up later.
                count = Mathf.Min(count, available);
                available -= count;
                emissionBudget -= count;
                var j = (i + 1) % worldPoints.Length;
                var tangent = (worldPoints[j] - worldPoints[i]).normalized;
                var outward = Vector3.Cross(up, tangent).normalized;
                for (var p = 0; p < count; p++)
                {
                    var t = segment.Sample(UnityEngine.Random.value);
                    var position = Vector3.Lerp(worldPoints[i], worldPoints[j], t);
                    var depth = Mathf.Max(0, Mathf.Lerp(depths[i], depths[j], t));
                    var hullContact = position;
                    var overflowHeight = 0f;
                    bool overGunwale = false;
                    // Follow the true crest. Above the rail only world height
                    // increases: keep the curtain aligned with the hull edge
                    // instead of projecting far outwards along a heeled hull-up.
                    if (gunwaleOverflow)
                    {
                        float maximumRise = transform.TransformVector(waterlineUp.normalized * GunwaleHeightAlongEdge(i, t)).magnitude;
                        var rail = position + up.normalized * maximumRise;
                        if (!TryProjectGunwaleEmissionOrigin(position, up, position.y + depth, maximumRise,
                            out position, out overGunwale)) continue;
                        hullContact = overGunwale ? rail : position;
                        overflowHeight = overGunwale ? Mathf.Max(0, position.y - rail.y) : 0;
                    }
                    else if (!TryProjectEmissionOrigin(position, up, surfaceHeight, out position)) continue;
                    else hullContact = position;
                    var liftAxis = overGunwale ? up.normalized : Vector3.up;
                    var horizontal = overGunwale ? -outward : outward;
                    var angle = ((overGunwale ? inwardLaunchAngle : launchAngle)
                        + UnityEngine.Random.Range(-directionSpread, directionSpread)) * Mathf.Deg2Rad;
                    var direction = (horizontal * Mathf.Cos(angle) + liftAxis * Mathf.Sin(angle)).normalized;
                    direction = Quaternion.AngleAxis(UnityEngine.Random.Range(-directionSpread, directionSpread), liftAxis) * direction;
                    var velocity = direction * LaunchSpeed(depth * strengthMultipliers[i], velocityPerMetre, maximumSpeed);
                    if (body != null) velocity += body.GetPointVelocity(hullContact);
                    var particleLifetime = lifetime * UnityEngine.Random.Range(.7f, 1.3f);
                    var size = particleSize * UnityEngine.Random.Range(.65f, 1.4f);
                    if (overflowHeight > 0)
                    {
                        // Let tall sheets reach the deck, with larger droplets
                        // to conceal the water cutout. Existing count/rate caps
                        // still bound the effect during extreme waves.
                        var fallTime = Mathf.Sqrt(2 * overflowHeight / Mathf.Max(.1f, Mathf.Abs(Physics.gravity.y)));
                        particleLifetime = Mathf.Max(particleLifetime, Mathf.Min(3f, fallTime + .25f));
                        size *= Mathf.Lerp(1, 2.5f, Mathf.Clamp01(overflowHeight / 3));
                    }
                    particles.Emit(new ParticleSystem.EmitParams
                    {
                        position = position,
                        velocity = velocity,
                        startLifetime = particleLifetime,
                        startSize = size,
                        startColor = new Color(.86f, .93f, .96f, .75f)
                    }, 1);
                }
            }
            firstSegment = (firstSegment + 1) % worldPoints.Length;
        }

        private WetSegment GetEmissionSegment(int i, int j)
        {
            if (!valid[i] || !valid[j]) return default;
            float a = waterline[i].z, b = waterline[j].z;
            if (a < minimumEmissionZ && b < minimumEmissionZ) return default;
            float start = a < minimumEmissionZ ? (minimumEmissionZ - a) / (b - a) : 0;
            float end = b < minimumEmissionZ ? (minimumEmissionZ - a) / (b - a) : 1;
            float length = Vector3.Distance(worldPoints[i], worldPoints[j]);
            return WetSegment.Between(depths[i], depths[j], length, start, end);
        }

        internal static bool TryProjectEmissionOrigin(Vector3 point, Vector3 hullUp,
            float surfaceHeight, out Vector3 origin)
        {
            origin = point;
            // A hull on its side has no stable upward intersection. Do not
            // launch distant spray or reverse the lift direction when capsized.
            if (hullUp.y <= .01f) return false;
            origin += hullUp * ((surfaceHeight - point.y) / hullUp.y);
            return true;
        }

        internal static bool TryProjectGunwaleEmissionOrigin(Vector3 point, Vector3 hullUp,
            float surfaceHeight, float maximumRise, out Vector3 origin, out bool overGunwale)
        {
            origin = point;
            overGunwale = false;
            var up = hullUp.normalized;
            if (up.y <= .01f) return false;
            float rise = (surfaceHeight - point.y) / up.y;
            float cap = Mathf.Max(0, maximumRise);
            overGunwale = rise >= cap;
            origin += up * Mathf.Min(rise, cap);
            if (overGunwale) origin.y = surfaceHeight;
            return true;
        }

        internal static void SampleWindow(float configuredAge, float frameSeconds, out float hold, out float fade)
        {
            hold = Mathf.Max(configuredAge, Mathf.Min(2f, frameSeconds * 8f));
            fade = Mathf.Max(hold + .3f, Mathf.Min(4f, hold * 2f));
        }

        internal static float StrengthMultiplier(Vector3 shipVelocity, Vector3 waveVelocity, Vector3 outward, float influence)
        {
            var relative = shipVelocity - waveVelocity;
            var horizontalOutward = Vector3.ProjectOnPlane(outward, Vector3.up).normalized;
            var closingSpeed = Mathf.Max(0, Vector3.Dot(relative, horizontalOutward)) + Mathf.Max(0, -relative.y);
            return 1 + Mathf.Max(0, influence) * closingSpeed;
        }

        internal static float LaunchSpeed(float depth, float gain, float cap)
            => Mathf.Min(Mathf.Max(0, cap), Mathf.Max(0, depth) * Mathf.Max(0, gain));

        internal readonly struct WetSegment
        {
            internal readonly float Start, End, DepthStart, DepthEnd, Integral;
            private WetSegment(float start, float end, float a, float b, float length)
            { Start = start; End = end; DepthStart = a; DepthEnd = b; Integral = length * (end - start) * (a + b) * .5f; }

            internal static WetSegment Between(float a, float b, float length, float start = 0, float end = 1)
            {
                if (a <= 0 && b <= 0) return default;
                if (a < 0) start = Mathf.Max(start, a / (a - b));
                if (b < 0) end = Mathf.Min(end, a / (a - b));
                return end > start
                    ? new WetSegment(start, end, Mathf.Max(0, Mathf.Lerp(a, b, start)), Mathf.Max(0, Mathf.Lerp(a, b, end)), length)
                    : default;
            }

            internal float Sample(float uniform)
            {
                // Invert the integral of the linear density across the wet interval.
                var area = Mathf.Clamp01(uniform) * (DepthStart + DepthEnd) * .5f;
                var denominator = DepthStart + Mathf.Sqrt(Mathf.Max(0,
                    DepthStart * DepthStart + 2 * (DepthEnd - DepthStart) * area));
                var t = uniform >= 1 ? 1 : denominator > .000001f ? 2 * area / denominator : 0;
                return Mathf.Lerp(Start, End, t);
            }
        }

        private void CreateParticles()
        {
            var child = new GameObject("Waterline spray") { hideFlags = HideFlags.DontSave, layer = gameObject.layer };
            child.transform.SetParent(transform, false);
            particles = child.AddComponent<ParticleSystem>();
            particles.Stop(true, ParticleSystemStopBehavior.StopEmittingAndClear);
            var main = particles.main;
            main.playOnAwake = false;
            main.simulationSpace = ParticleSystemSimulationSpace.World;
            main.scalingMode = ParticleSystemScalingMode.Shape;
            main.maxParticles = maximumParticles;
            main.gravityModifier = 1f;
            main.cullingMode = ParticleSystemCullingMode.AlwaysSimulate;
            var emission = particles.emission;
            emission.enabled = false;
            var shape = particles.shape;
            shape.enabled = false;
            var collision = particles.collision;
            collision.enabled = false; // Spray is deliberately allowed to leave through the hull.
            var colour = particles.colorOverLifetime;
            colour.enabled = true;
            var gradient = new Gradient();
            gradient.SetKeys(new[] { new GradientColorKey(Color.white, 0), new GradientColorKey(Color.white, 1) },
                new[] { new GradientAlphaKey(1, 0), new GradientAlphaKey(.8f, .35f), new GradientAlphaKey(0, 1) });
            colour.color = gradient;
            var size = particles.sizeOverLifetime;
            size.enabled = true;
            size.size = new ParticleSystem.MinMaxCurve(1, AnimationCurve.Linear(0, 1, 1, .2f));
            var renderer = particles.GetComponent<ParticleSystemRenderer>();
            particleRenderer = renderer;
            renderer.sharedMaterial = sprayMaterial;
            renderer.renderMode = ParticleSystemRenderMode.Billboard;
            // Face the camera's position individually, including close-up views.
            renderer.alignment = ParticleSystemRenderSpace.Facing;
            renderer.shadowCastingMode = ShadowCastingMode.Off;
            renderer.receiveShadows = true;
            renderer.lightProbeUsage = LightProbeUsage.Off;
            renderer.reflectionProbeUsage = ReflectionProbeUsage.Off;
            particles.Play();
        }

        private void ResetEmission()
        {
            sampledFrame = -1;
            emissionBudget = 0;
            if (fractions == null) return;
            Array.Clear(fractions, 0, fractions.Length);
        }

        private void ReleaseSampler() { sampler?.Dispose(); sampler = null; ResetEmission(); }
        private void OnDisable() { ReleaseSampler(); if (particles != null) particles.Stop(true, ParticleSystemStopBehavior.StopEmitting); }
        private void OnDestroy() { if (particles != null) UnityObjectLifetime.DestroyUnityObject(particles.gameObject); }

        private void OnDrawGizmosSelected()
        {
            if (waterline == null || waterline.Length < 3) return;
            Gizmos.color = Color.cyan;
            for (var i = 0; i < waterline.Length; i++)
            {
                var a = transform.TransformPoint(waterline[i]);
                var b = transform.TransformPoint(waterline[(i + 1) % waterline.Length]);
                Gizmos.DrawLine(a, b);
                Gizmos.DrawSphere(a, .06f);
                Gizmos.DrawRay((a + b) * .5f, Vector3.Cross(transform.TransformDirection(waterlineUp), (b - a).normalized) * .4f);
            }
            if (!gunwaleOverflow) return;
            Gizmos.color = new Color(1, .65f, .15f);
            for (var i = 0; i < waterline.Length; i++)
            {
                var a = transform.TransformPoint(waterline[i] + waterlineUp.normalized * GetGunwaleHeight(i));
                var b = transform.TransformPoint(waterline[(i + 1) % waterline.Length] + waterlineUp.normalized * GetGunwaleHeight((i + 1) % waterline.Length));
                Gizmos.DrawLine(a, b);
                var outward = Vector3.Cross(transform.TransformDirection(waterlineUp), (b - a).normalized).normalized;
                Gizmos.DrawRay((a + b) * .5f, -outward * .7f);
            }
        }
    }
}
