using System.Reflection;
using Motu.Islands;
using Motu.Settings;
using Motu.Towns;
using NUnit.Framework;
using UnityEngine;
using UnityEngine.Rendering;
using UnityEngine.Rendering.Universal;

namespace Motu.Tests
{
    public sealed class HarbourIntegrationTests
    {
        [Test]
        public void OnlyCentralSouthernTileRequestsHarbourAndUsesItsOwnHorizon()
        {
            var owner = new GameObject("Starting harbour request");
            try
            {
                var factory = owner.AddComponent<CoherentIslandFactory>();
                SetField(factory, "riverSettings", new IslandRiverSettings());
                SetField(factory, "reedSettings", new IslandReedSettings());
                SetField(factory, "fernSettings", new IslandFernSettings());
                SetField(factory, "renderingSettings", new IslandRenderingSettings());
                factory.CoastalStripGeneration.UseSnapshotCache = true;
                factory.TownSettings.enabled = false;
                var cell = factory.StartingHarbourCell;
                var start = factory.CreateIslandGenerationRequest(cell);
                var neighbour = factory.CreateIslandGenerationRequest(cell + Vector2Int.right);
                var alias = factory.CreateIslandGenerationRequest(cell + Vector2Int.right * factory.WorldSectionCount);
                var north = factory.CreateIslandGenerationRequest(new Vector2Int(0, factory.TopCoastRow));

                Assert.That(cell, Is.EqualTo(new Vector2Int(0, factory.BottomCoastRow)));
                Assert.That(start.StartingHarbourRequested, Is.True);
                Assert.That(neighbour.StartingHarbourRequested, Is.False);
                Assert.That(alias.StartingHarbourRequested, Is.False);
                Assert.That(north.StartingHarbourRequested, Is.False);
                Assert.That(start.SnapshotPath, Is.EqualTo(alias.SnapshotPath));
                Assert.That(start.TownRoadHorizonPath,
                    Is.Not.Null.And.Not.EqualTo(IslandHorizonCache.PathFor(start.SnapshotPath)));
                Assert.That(alias.TownRoadHorizonPath, Is.Null);
            }
            finally { Object.DestroyImmediate(owner); }
        }

        [Test]
        public void StartingHarbourRejectsAnOrdinaryCoastalPierReport()
        {
            const string json = "{\"pier\":{\"id\":\"coastal-pier\",\"berth\":{\"position\":[0,0,0]}}}";
            var town = new TownPreparedData();
            TownNative.ApplyCapitalPierReport(town, json, TownPierSite.Coast, requireHarbourWall: true);
            Assert.That(town.pier, Is.Null);
            Assert.That(town.pierDiagnostic, Is.EqualTo("starting_harbour_wall_missing"));

            TownNative.ApplyCapitalPierReport(town, json, TownPierSite.Coast);
            Assert.That(town.pier.site, Is.EqualTo(TownPierSite.Coast));
        }

        [Test]
        public void HarbourSharesTextureFreeStoneAndKeepsTheSurveyedSeaElevation()
        {
            var owner = new GameObject("Starting harbour renderer");
            owner.transform.position = new Vector3(300f, 12f, 500f);
            TownRenderer town = null;
            try
            {
                var triangle = new TownMesh
                {
                    positions = new[] { 1000f, 1000, 5, 1001, 1000, 5, 1000, 1001, 5 },
                    normals = new[] { 0f, 0, 1, 0, 0, 1, 0, 0, 1 },
                    uvs = new[] { 0f, 0, 1, 0, 0, 1 },
                    indices = new[] { 0, 1, 2 },
                };
                var pier = new TownCapitalPier
                {
                    id = "starting-pier",
                    site = TownPierSite.Coast,
                    start = new[] { 1000f, 1000, 5 },
                    end = new[] { 1000f, 1020, 5 },
                    timber = triangle, stone = triangle, metal = triangle, coarse_timber = triangle,
                    coarse_stone = triangle, collision = triangle, navigation = triangle, wall = triangle,
                    berth = new TownPierBerthDefinition
                    {
                        position = new[] { 1005f, 1020, 2 },
                        approach = new[] { 1005f, 1040, 2 },
                        heading = new[] { 0f, 1 },
                    },
                };
                town = TownRenderer.Install(owner.transform, new TownPreparedData { pier = pier },
                    TownRenderer.NativeWorldSizeMetres * .5f);
                var berth = town.CapitalPierBerth;
                var wall = berth.transform.Find("Harbour Breakwater");
                var mesh = wall.GetComponent<MeshFilter>().sharedMesh;
                Assert.That(wall.GetComponent<MeshCollider>().sharedMesh, Is.SameAs(mesh));
                var stone = wall.GetComponent<MeshRenderer>().sharedMaterial;
                Material PierMaterial(string name) => berth.transform.Find(name).GetComponent<MeshRenderer>().sharedMaterial;
                Assert.That(PierMaterial("PierStone"), Is.SameAs(stone));
                Assert.That(PierMaterial("PierStoneCoarse"), Is.SameAs(stone));
                Assert.That(stone.IsKeywordEnabled("_PIER_STONE"), Is.True);
                Assert.That(stone.GetTexture("_BaseMap"), Is.Null);
                Assert.That(stone.GetTexture("_NormalMap"), Is.Null);
                Assert.That(stone.GetTexture("_Masks"), Is.Null);
                Assert.That(PierMaterial("PierTimber").IsKeywordEnabled("_PIER_STONE"), Is.False);
                Assert.That(PierMaterial("PierMetal").IsKeywordEnabled("_PIER_STONE"), Is.False);
                Assert.That(stone.GetFloat("_PierSeaLevel"), Is.EqualTo(berth.Position.y));
                Assert.That(wall.TransformPoint(mesh.vertices[0]), Is.EqualTo(berth.LandheadPosition));
                Assert.That(berth.Position, Is.EqualTo(new Vector3(302.5f, 13f, 510f)));
            }
            finally
            {
                town?.ReleaseOwnedResources();
                Object.DestroyImmediate(owner);
            }
        }

        [Test]
        public void PierStoneDarkensThroughTheSurveyedWaterline()
        {
            if (SystemInfo.graphicsDeviceType == GraphicsDeviceType.Null
                || GraphicsSettings.currentRenderPipeline is not UniversalRenderPipelineAsset)
            {
                Assert.Ignore("Pier stone rendering requires a graphics device and URP.");
            }

            const int layer = 29, size = 128;
            var owner = new GameObject("Pier stone visual validation");
            var quad = new Mesh
            {
                vertices = new[] { new Vector3(-2f, -2f), new Vector3(2f, -2f), new Vector3(2f, 2f), new Vector3(-2f, 2f) },
                triangles = new[] { 0, 2, 1, 0, 3, 2 },
                normals = new[] { Vector3.back, Vector3.back, Vector3.back, Vector3.back },
            };
            var stone = new Material(Resources.Load<Shader>("Towns/TownBuilding"));
            var target = new RenderTexture(size, size, 24);
            var image = new Texture2D(size, size, TextureFormat.RGB24, false);
            var previousTarget = RenderTexture.active;
            var previousSun = RenderSettings.sun;
            var previousAmbientMode = RenderSettings.ambientMode;
            var previousAmbientLight = RenderSettings.ambientLight;
            var previousFog = RenderSettings.fog;
            try
            {
                stone.EnableKeyword("_PIER_STONE");
                stone.SetVector("_Grub0", new Vector4(0f, 0f, 1.5f, 1.25f));
                var surface = Child("Stone surface");
                surface.AddComponent<MeshFilter>().sharedMesh = quad;
                surface.AddComponent<MeshRenderer>().sharedMaterial = stone;
                var camera = Child("Stone camera").AddComponent<Camera>();
                camera.enabled = false;
                camera.transform.position = new Vector3(0f, 0f, -8f);
                camera.orthographic = true;
                camera.orthographicSize = 2f;
                camera.aspect = 1f;
                camera.cullingMask = 1 << layer;
                camera.allowHDR = false;
                camera.allowMSAA = false;
                camera.clearFlags = CameraClearFlags.Color;
                camera.backgroundColor = new Color(.05f, .15f, .25f);
                camera.GetUniversalAdditionalCameraData().renderPostProcessing = false;
                var sun = Child("Stone light").AddComponent<Light>();
                sun.type = LightType.Directional;
                sun.intensity = 1.3f;
                sun.cullingMask = 1 << layer;
                sun.transform.rotation = Quaternion.LookRotation(new Vector3(1f, -.65f, 1f));
                RenderSettings.sun = sun;
                RenderSettings.ambientMode = AmbientMode.Flat;
                RenderSettings.ambientLight = new Color(.45f, .45f, .45f);
                RenderSettings.fog = false;

                Render(0f);
                var dry = Brightness(1.3f);
                var shoreline = Brightness(.1f);
                var submerged = Brightness(-1.6f);
                Assert.That(dry, Is.GreaterThan(shoreline + .04f));
                Assert.That(shoreline, Is.GreaterThan(submerged + .04f));

                var original = Brightness(.85f);
                Render(.8f);
                Assert.That(Brightness(.85f), Is.LessThan(original - .04f));

                GameObject Child(string name)
                {
                    var child = new GameObject(name) { layer = layer };
                    child.transform.SetParent(owner.transform, false);
                    return child;
                }

                void Render(float seaLevel)
                {
                    stone.SetFloat("_PierSeaLevel", seaLevel);
                    RenderPipeline.SubmitRenderRequest(camera,
                        new UniversalRenderPipeline.SingleCameraRequest { destination = target });
                    RenderTexture.active = target;
                    image.ReadPixels(new Rect(0, 0, size, size), 0, 0);
                    image.Apply();
                }

                float Brightness(float height)
                {
                    int y = Mathf.RoundToInt((height + 2f) * (size / 4f));
                    float total = 0f;
                    for (int x = size / 4; x < size * 3 / 4; x++) total += image.GetPixel(x, y).grayscale;
                    return total / (size / 2);
                }
            }
            finally
            {
                RenderSettings.sun = previousSun;
                RenderSettings.ambientMode = previousAmbientMode;
                RenderSettings.ambientLight = previousAmbientLight;
                RenderSettings.fog = previousFog;
                RenderTexture.active = previousTarget;
                Object.DestroyImmediate(owner);
                Object.DestroyImmediate(stone);
                Object.DestroyImmediate(quad);
                Object.DestroyImmediate(target);
                Object.DestroyImmediate(image);
            }
        }

        private static void SetField(CoherentIslandFactory factory, string name, object value) =>
            typeof(CoherentIslandFactory).GetField(name, BindingFlags.Instance | BindingFlags.NonPublic)
                .SetValue(factory, value);
    }
}
