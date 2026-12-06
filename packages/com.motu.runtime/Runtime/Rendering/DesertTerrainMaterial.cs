using System;
using Motu.Islands;
using Motu.Settings;
using UnityEngine;
using static Motu.Rendering.UnityObjectLifetime;

namespace Motu.Rendering
{
    internal sealed class DesertTerrainMaterial : IDisposable
    {
        internal Material Material { get; private set; }
        private SharedNoiseTexture cliffNoiseLease;
        private SharedNoiseTexture weatherNoiseLease;

        internal DesertTerrainMaterial(IslandMaterialColours colours, IslandRenderingSettings rendering,
            Texture2D weatherNoise = null)
        {
            if (rendering == null) throw new ArgumentNullException(nameof(rendering));
            try
            {
                Material = IslandMaterialFactory.CreateMaterial("Motu/Terrain Unified", Color.white,
                    rendering.TerrainMaterial, 2000f);
                Material.name = "Shared desert terrain material";
                Material.DisableKeyword("MOTU_TERRAIN_LOD1");
                Material.EnableKeyword("MOTU_TERRAIN_LOD2");

                Material.SetColor("_GroundDirtColor", colours.Dirt);
                Material.SetColor("_RockColor", colours.Stone);
                Material.SetColor("_SandColor", colours.Sand);
                Material.SetFloat("_WorldNormalWeight", 0f);
                Material.SetFloat("_OcclusionStrength", 0f);
                Material.SetFloat("_GrassEnabled", 0f);
                Material.SetFloat("_SnowLine", 10000f);
                Material.SetFloat("_MotuForestShadowStrength", 0f);
                Material.SetVector("_MotuTerrainSeam", Vector4.zero);
                Material.SetVector("_MotuWheatGroundUV", Vector4.zero);
                Material.SetFloat("_RockPatchNoiseDetailScale", 8f);
                Material.SetFloat("_SandPatchNoiseWorldSize", rendering.SandPatchSizeMetres);
                Material.SetFloat("_GrassPatchNoiseWorldSize", rendering.GrassPatchSizeMetres);

                var cliffNoise = rendering.CliffDetailNoise;
                if (cliffNoise == null)
                {
                    cliffNoiseLease = SharedNoiseTexture.Acquire(SharedNoiseTexture.Kind.Cliff);
                    cliffNoise = (Texture3D)cliffNoiseLease.Texture;
                }
                if (weatherNoise == null)
                {
                    weatherNoiseLease = SharedNoiseTexture.Acquire(SharedNoiseTexture.Kind.Weather);
                    weatherNoise = (Texture2D)weatherNoiseLease.Texture;
                }
                Material.SetTexture("_CliffNoise3D", cliffNoise);
                Material.SetTexture("_GrassPatchNoise", weatherNoise);
            }
            catch
            {
                Dispose();
                throw;
            }
        }

        public void Dispose()
        {
            DestroyUnityObject(Material);
            Material = null;
            cliffNoiseLease?.Dispose();
            weatherNoiseLease?.Dispose();
            cliffNoiseLease = weatherNoiseLease = null;
        }
    }
}
