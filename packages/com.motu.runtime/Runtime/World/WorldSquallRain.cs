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
        internal static Vector2 Drift(Vector2 wind) => Vector2.ClampMagnitude(wind * .85f, 40f);

        internal static bool IsSheltered(Camera camera)
        {
            if (camera == null || camera.cameraType != CameraType.Game) return false;
            var scene = camera.gameObject.scene;
            if (!scene.IsValid()) return false;

            // Cast from the sky so one-sided deck and roof meshes count as cover.
            const float roofReach = 32f;
            var above = camera.transform.position + Vector3.up * roofReach;
            return scene.GetPhysicsScene().Raycast(above, Vector3.down, out var hit, roofReach - .02f,
                Physics.DefaultRaycastLayers, QueryTriggerInteraction.Ignore)
                && hit.collider is not CharacterController;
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
