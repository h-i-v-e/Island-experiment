Shader "Hidden/Motu/Tests/Coastal Terrain Field"
{
    Properties
    {
        _MotuTerrainFieldOffset ("Logical offset", Vector) = (0,0,0,0)
        _MotuTerrainSeam ("Coastal half width and collar", Vector) = (0,0,0,0)
        _ProbeBakedMap ("Probe baked map weight", Float) = 0
        _ProbeLocalPosition ("Local sample", Vector) = (0,0,0,0)
        _ProbeRoadCoverage ("Probe road coverage", Float) = 0
        _ProbeWheatCoverage ("Probe wheat coverage", Float) = 0
        _ProbeDirtProjection ("Probe dirt projection", Float) = 0
        _ProbeDirtOverride ("Dirt override", Float) = 0
        _ProbeNormalUp ("Surface normal up component", Float) = 1
        _ProbeSlopeArea ("Slope width, depth and normal gradient", Vector) = (0,0,0,0)
        _ProbeEnvironment ("Terrain environment", Vector) = (0,0,0,1)
        _CliffNoisePeriod ("Noise period", Float) = 160
        _CliffNoiseDetailScale ("Cliff detail frequency", Float) = 16
        _RockPatchNoiseDetailScale ("Rock mask detail frequency", Float) = 8
        _RockBoundaryNoiseStrength ("Dirt and stone edge noise strength", Float) = 0
        _DirtNormalStrength ("Dirt normal strength", Float) = 0.12
        _SnowLine ("Snow Line", Float) = 1000
        [NoScaleOffset] _CliffNoise3D ("Noise", 3D) = "gray" {}
        [NoScaleOffset] _GrassPatchNoise ("Grass patches", 2D) = "white" {}
        [NoScaleOffset] _MotuWheatGroundMask ("Wheat ground coverage", 2D) = "black" {}
        _MotuWheatGroundUV ("Wheat ground coordinates", Vector) = (0,0,0,0)
        _TerrainLayerWorldSizesB ("Beach and stones metres", Vector) = (3,2,0,0)
    }
    SubShader
    {
        Pass
        {
            ZTest Always ZWrite Off Cull Off
            HLSLPROGRAM
            #pragma target 3.5
            #pragma vertex vert_img
            #pragma fragment frag
            #include "Packages/com.motu.runtime/Runtime/Shaders/MotuUrp.hlsl"
            #include "Packages/com.motu.runtime/Runtime/Shaders/TerrainCoverageCommon.cginc"
            half _CliffNoiseDetailScale;
            half _CliffNormalStrength;
            half _DirtNormalStrength;
            #include "Packages/com.motu.runtime/Runtime/Shaders/TerrainRockCommon.cginc"
            float4 _ProbeLocalPosition;
            float4 _ProbeSlopeArea;
            float4 _ProbeEnvironment;
            float _ProbeBakedMap;
            float _ProbeRoadCoverage;
            float _ProbeWheatCoverage;
            float _ProbeDirtProjection;
            half _ProbeDirtOverride;
            half _ProbeNormalUp;
            float4 frag(v2f_img input) : SV_Target
            {
                if (_ProbeBakedMap > 0.5)
                    return MotuTerrainBakedMapWeight(_ProbeLocalPosition.xyz).xxxx;
                if (_ProbeDirtProjection > 0.5)
                {
                    float2 offset = (input.uv - 0.5) * _ProbeSlopeArea.xy;
                    float3 localPosition = _ProbeLocalPosition.xyz + float3(offset.x, 0, offset.y);
                    float normalUp = saturate(_ProbeNormalUp + offset.x * _ProbeSlopeArea.z);
                    MotuTerrainCoverage coverage = MotuBuildTerrainCoverage(
                        localPosition, normalUp,
                        half4(_ProbeDirtOverride, 0, 0, 0), _ProbeEnvironment);
                    half projection = MotuDirtTextureProjection(coverage.topProjection, 0.25h, normalUp);
                    half3 normal = MotuProceduralDirtNormal(half3(0, 1, 0),
                        MotuTerrainFieldPosition(localPosition), coverage.noise.broad, _DirtNormalStrength);
                    return float4(projection, coverage.dirt, coverage.rock, normal.x);
                }
                if (_ProbeWheatCoverage > 0.5 || _ProbeRoadCoverage > 0.5)
                {
                    MotuTerrainCoverage coverage = MotuBuildTerrainCoverage(
                        _ProbeLocalPosition.xyz, _ProbeNormalUp,
                        half4(_ProbeDirtOverride, 1, 0, 0), _ProbeEnvironment);
                    if (_ProbeWheatCoverage > 0.5)
                        return float4(MotuWheatGroundCoverage(_ProbeLocalPosition.xz),
                            coverage.grass, coverage.forestFloor, coverage.stones);
                    return float4(coverage.dirt, coverage.road, coverage.gravel, 1);
                }
                return float4(MotuSampleTerrainNoise(_ProbeLocalPosition.xyz).broad,
                    frac(MotuLayerUv(_ProbeLocalPosition.xyz, MOTU_LAYER_BEACH).x));
            }
            ENDHLSL
        }
    }
}
