using System.Collections.Generic;
using Motu.Islands;
using UnityEngine;

namespace Motu.Streaming
{
    public sealed partial class TerrainTileStreamer
    {
        private const float ReflectionSwitchMargin = 2f;

        internal static bool TrySelectReflectionLake(Camera camera, Plane sea, bool seaVisible,
            Plane? previousLake, Plane[] frustum, out Plane lake)
        {
            GeometryUtility.CalculateFrustumPlanes(camera, frustum);
            var eye = camera.transform.position;
            var selection = new ReflectionLakeSelection(previousLake);
            var residents = TerrainAreaPin.Residents;
            for (var i = 0; i < residents.Count; i++)
            {
                var terrain = residents[i];
                if (terrain == null || terrain.disposed || terrain.riverRoot == null
                    || !terrain.riverRoot.activeInHierarchy)
                    continue;
                foreach (var group in terrain.riverGroups.Values)
                {
                    if (group.root == null || !group.root.activeInHierarchy)
                        continue;
                    foreach (var tile in group.tiles)
                        tile?.reflectionLake?.Consider(eye, camera.cullingMask, frustum, ref selection);
                }
            }
            if (!selection.TryGetLake(out lake, out var distance))
                return false;

            var keepingLake = previousLake.HasValue && ReflectionPlanesMatch(previousLake.Value, lake);
            var seaLimit = distance + (keepingLake ? -ReflectionSwitchMargin : ReflectionSwitchMargin);
            return !seaVisible || !SeaWithinDistance(eye, sea, seaLimit, frustum);
        }

        internal static bool ReflectionPlanesMatch(Plane a, Plane b) =>
            Vector3.Dot(a.normal, b.normal) > .99999f && Mathf.Abs(a.distance - b.distance) < .01f;

        private static bool SeaWithinDistance(Vector3 eye, Plane sea, float distance, Plane[] frustum)
        {
            var height = Mathf.Abs(sea.GetDistanceToPoint(eye));
            if (height >= distance)
                return false;
            var foot = sea.ClosestPointOnPlane(eye);
            var radius = Mathf.Sqrt(distance * distance - height * height);
            // The sea only has to beat the lake's distance. Probe the
            // corresponding disc, with a finer grid close to the shore.
            var spacing = Mathf.Max(2f, radius / 24f);
            if (VisibleOceanSample(foot, frustum))
                return true;

            var right = Vector3.Cross(sea.normal, Vector3.forward);
            if (right.sqrMagnitude < .001f)
                right = Vector3.Cross(sea.normal, Vector3.right);
            right.Normalize();
            var forward = Vector3.Cross(right, sea.normal);
            var steps = Mathf.CeilToInt(radius / spacing);
            for (var ring = 1; ring <= steps; ring++)
            {
                var offset = ring * spacing;
                for (var i = -ring; i <= ring; i++)
                {
                    var along = i * spacing;
                    if (along * along + offset * offset >= radius * radius)
                        continue;
                    var horizontal = right * along;
                    var vertical = forward * offset;
                    if (VisibleOceanSample(foot + horizontal + vertical, frustum)
                        || VisibleOceanSample(foot + horizontal - vertical, frustum))
                        return true;
                    if (Mathf.Abs(i) != ring
                        && (VisibleOceanSample(foot + right * offset + forward * along, frustum)
                            || VisibleOceanSample(foot - right * offset + forward * along, frustum)))
                        return true;
                }
            }
            return false;
        }

        private static bool VisibleOceanSample(Vector3 point, Plane[] frustum)
        {
            foreach (var edge in frustum)
                if (edge.GetDistanceToPoint(point) < 0f)
                    return false;
            return IsOceanAt(point);
        }

        private static bool IsOceanAt(Vector3 point)
        {
            // The ocean extends through the gaps between resident terrain
            // sections. Inside a section, terrain above the plane hides it.
            var residents = TerrainAreaPin.Residents;
            for (var i = 0; i < residents.Count; i++)
            {
                var terrain = residents[i];
                if (terrain != null && terrain.HidesSeaAt(point))
                    return false;
            }
            return true;
        }

        private bool HidesSeaAt(Vector3 point)
        {
            var heights = colliderHeightMap;
            if (disposed || heights == null || worldSize <= 0f)
                return false;
            var local = transform.InverseTransformPoint(point);
            var u = local.x / worldSize + .5f;
            var v = local.z / worldSize + .5f;
            if (u < 0f || u > 1f || v < 0f || v > 1f)
                return false;
            var intervals = heights.dimension - 1;
            var x = u * intervals;
            var z = v * intervals;
            var ix = Mathf.Min(Mathf.FloorToInt(x), intervals - 1);
            var iz = Mathf.Min(Mathf.FloorToInt(z), intervals - 1);
            var a = Mathf.Lerp(heights.WorldHeightAt(ix, iz), heights.WorldHeightAt(ix + 1, iz), x - ix);
            var b = Mathf.Lerp(heights.WorldHeightAt(ix, iz + 1), heights.WorldHeightAt(ix + 1, iz + 1), x - ix);
            return Mathf.Lerp(a, b, z - iz) >= local.y;
        }

        internal struct ReflectionLakeSelection
        {
            private readonly Plane? previous;
            private Plane closest;
            private float best;
            private float previousDistance;

            internal ReflectionLakeSelection(Plane? previous)
            {
                this.previous = previous;
                closest = default;
                best = float.PositiveInfinity;
                previousDistance = float.PositiveInfinity;
            }

            internal void Consider(Plane plane, float distanceSquared)
            {
                if (distanceSquared < best)
                {
                    best = distanceSquared;
                    closest = plane;
                }
                if (distanceSquared < previousDistance && previous.HasValue
                    && ReflectionPlanesMatch(previous.Value, plane))
                    previousDistance = distanceSquared;
            }

            internal bool TryGetLake(out Plane lake, out float distance)
            {
                lake = closest;
                distance = Mathf.Sqrt(best);
                if (!float.IsFinite(distance))
                    return false;
                var previousMetres = Mathf.Sqrt(previousDistance);
                if (previous.HasValue && previousMetres <= distance + ReflectionSwitchMargin)
                {
                    lake = previous.Value;
                    distance = previousMetres;
                }
                return true;
            }
        }

        // Standing-water faces use the negative native lake chart.
        private static bool IsStandingWaterTriangle(Vector2[] uv, int a, int b, int c) =>
            uv[a].x < -.5f && uv[b].x < -.5f && uv[c].x < -.5f;

        internal sealed class ReflectionLakeTile
        {
            private readonly MeshRenderer renderer;
            private readonly List<(Vector3 a, Vector3 b, Vector3 c)> triangles;

            private ReflectionLakeTile(MeshRenderer renderer, List<(Vector3, Vector3, Vector3)> triangles)
            {
                this.renderer = renderer;
                this.triangles = triangles;
            }

            internal static ReflectionLakeTile Create(IslandPreparedMesh mesh, MeshRenderer renderer)
            {
                List<(Vector3, Vector3, Vector3)> triangles = null;
                for (var i = 0; i < mesh.triangles.Length; i += 3)
                {
                    var a = mesh.triangles[i];
                    var b = mesh.triangles[i + 1];
                    var c = mesh.triangles[i + 2];
                    if (!IsStandingWaterTriangle(mesh.uv, a, b, c))
                        continue;
                    var p = mesh.vertices[a];
                    var q = mesh.vertices[b];
                    var r = mesh.vertices[c];
                    if (Mathf.Abs(p.y - q.y) > .01f || Mathf.Abs(p.y - r.y) > .01f
                        || Mathf.Abs(Vector3.Cross(q - p, r - p).y) < .000001f)
                        continue;
                    (triangles ??= new()).Add((p, q, r));
                }
                return triangles == null ? null : new ReflectionLakeTile(renderer, triangles);
            }

            internal void Consider(Vector3 eye, int cullingMask, Plane[] frustum,
                ref ReflectionLakeSelection selection)
            {
                if (renderer == null || !renderer.enabled || !renderer.gameObject.activeInHierarchy
                    || (cullingMask & (1 << renderer.gameObject.layer)) == 0
                    || !GeometryUtility.TestPlanesAABB(frustum, renderer.bounds))
                    return;
                var matrix = renderer.localToWorldMatrix;
                var normal = renderer.worldToLocalMatrix.transpose.MultiplyVector(Vector3.up).normalized;
                foreach (var triangle in triangles)
                {
                    var a = matrix.MultiplyPoint3x4(triangle.a);
                    var b = matrix.MultiplyPoint3x4(triangle.b);
                    var c = matrix.MultiplyPoint3x4(triangle.c);
                    var visible = true;
                    foreach (var edge in frustum)
                    {
                        if (edge.GetDistanceToPoint(a) >= 0f || edge.GetDistanceToPoint(b) >= 0f
                            || edge.GetDistanceToPoint(c) >= 0f)
                            continue;
                        visible = false;
                        break;
                    }
                    if (!visible)
                        continue;
                    var plane = new Plane(normal, a);
                    var foot = plane.ClosestPointOnPlane(eye);
                    var lateralDistance = DistanceSquaredToTriangle(foot, a, b, c, normal);
                    selection.Consider(plane, (eye - foot).sqrMagnitude + lateralDistance);
                }
            }

            private static float DistanceSquaredToTriangle(Vector3 p, Vector3 a, Vector3 b,
                Vector3 c, Vector3 normal)
            {
                var ab = Vector3.Dot(Vector3.Cross(b - a, p - a), normal);
                var bc = Vector3.Dot(Vector3.Cross(c - b, p - b), normal);
                var ca = Vector3.Dot(Vector3.Cross(a - c, p - c), normal);
                if ((ab >= 0f && bc >= 0f && ca >= 0f) || (ab <= 0f && bc <= 0f && ca <= 0f))
                    return 0f;
                return Mathf.Min(DistanceSquaredToEdge(p, a, b),
                    Mathf.Min(DistanceSquaredToEdge(p, b, c), DistanceSquaredToEdge(p, c, a)));
            }

            private static float DistanceSquaredToEdge(Vector3 p, Vector3 a, Vector3 b)
            {
                var edge = b - a;
                var fraction = Mathf.Clamp01(Vector3.Dot(p - a, edge) / edge.sqrMagnitude);
                return (p - (a + edge * fraction)).sqrMagnitude;
            }
        }
    }
}
