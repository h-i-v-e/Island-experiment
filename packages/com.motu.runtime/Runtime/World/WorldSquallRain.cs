using UnityEngine;
using UnityEngine.SceneManagement;

namespace Motu.World
{
    // Shared by nearby droplets and camera surface wetness. Rain falls along
    // the wind, independently of the squall's own wandering travel direction.
    internal static class WorldSquallRain
    {
        internal const float FallSpeed = 38f;
        internal const float ParticleLifetime = 1.35f;
        private const float RoofReach = 32f;

        internal static Vector2 Drift(Vector2 wind) => Vector2.ClampMagnitude(wind * .85f, 40f);

        internal static bool IsSheltered(Camera camera)
        {
            if (camera == null || camera.cameraType != CameraType.Game) return false;
            var scene = camera.gameObject.scene;
            if (!scene.IsValid()) return false;

            var physics = scene.GetPhysicsScene();
            var above = camera.transform.position + Vector3.up * RoofReach;
            if (!HasOverheadCover(physics, above)) return false;

            // A yardarm can cross the centre ray as the ship rolls. A roof
            // shelters the camera and most of the space immediately around it.
            const float coverRadius = .45f;
            var across = Vector3.right * coverRadius;
            var along = Vector3.forward * coverRadius;
            int nearbyHits = HasOverheadCover(physics, above + across) ? 1 : 0;
            nearbyHits += HasOverheadCover(physics, above - across) ? 1 : 0;
            nearbyHits += HasOverheadCover(physics, above + along) ? 1 : 0;
            nearbyHits += HasOverheadCover(physics, above - along) ? 1 : 0;
            return nearbyHits >= 3;
        }

        private static bool HasOverheadCover(PhysicsScene physics, Vector3 above)
        {
            // Cast from above for one-sided deck and roof meshes. Look past
            // nearly vertical surfaces (such as canvas) to find a roof below.
            float reach = RoofReach - .02f;
            while (reach > 0 && physics.Raycast(above, Vector3.down, out var hit, reach,
                Physics.DefaultRaycastLayers, QueryTriggerInteraction.Ignore))
            {
                if (hit.normal.y >= .25f && hit.collider is not CharacterController) return true;
                float advance = hit.distance + .001f;
                above += Vector3.down * advance;
                reach -= advance;
            }
            return false;
        }

        internal static float IntensityAt(WorldSquallState state, SquallWeatherSettings settings,
            Vector3 viewer, Vector2 drift, float cloudBaseWorldY)
        {
            if (!settings.Enabled || !state.Active || state.Strength <= .001f || viewer.y >= cloudBaseWorldY) return 0;
            var diameter = Mathf.Clamp(state.DiameterMetres, SquallWeatherSettings.MinimumSupportedDiameterMetres,
                SquallWeatherSettings.MaximumSupportedDiameterMetres);
            var delta = new Vector2(viewer.x - state.Center.x, viewer.z - state.Center.z);
            delta -= drift * ((cloudBaseWorldY - viewer.y) / FallSpeed);
            var coverage = Mathf.SmoothStep(0, 1, 1 - delta.magnitude / (diameter * .5f));
            var activity = state.SpeedMultiplier / Mathf.Max(.001f, settings.MaximumSpeedMultiplier);
            return coverage * state.Strength * Mathf.Max(0, settings.RainIntensity) * Mathf.Lerp(.4f, 1, activity);
        }
    }
}
