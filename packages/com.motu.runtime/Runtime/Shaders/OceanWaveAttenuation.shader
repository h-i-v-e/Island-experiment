Shader "Hidden/Motu/Ocean Wave Attenuation"
{
    Properties
    {
        [NoScaleOffset] _SeaMask ("Sea Mask", 2D) = "white" {}
        [HideInInspector] _IslandWorldSize ("Island World Size", Float) = 2000
        [HideInInspector] _CompositionWorldRect ("Composition World Rect", Vector) = (0, 0, 1, 1)
        [HideInInspector] _DepthAllowancePower ("Depth Allowance Power", Float) = 1
        [HideInInspector] _DistanceAllowancePower ("Distance Allowance Power", Float) = 1
    }

    SubShader
    {
        Tags { "RenderPipeline"="UniversalPipeline" "RenderType" = "Opaque" }
        Cull Off
        ZWrite Off
        ZTest Always
        BlendOp Min
        Blend One One
        ColorMask RGBA

        HLSLINCLUDE
            #include "MotuUrp.hlsl"
            #include "SeaMaskCommon.cginc"

            sampler2D _SeaMask;
            float4x4 _IslandWorldToLocal;
            float _IslandWorldSize;
            float4 _CompositionWorldRect;
            float _DepthAllowancePower;
            float _DistanceAllowancePower;

            fixed4 SampleSeaMask(float2 uv)
            {
                float2 worldPosition = _CompositionWorldRect.xy
                    + uv * _CompositionWorldRect.zw;
                float3 islandLocal = mul(
                    _IslandWorldToLocal,
                    float4(worldPosition.x, 0.0, worldPosition.y, 1.0)).xyz;
                float2 islandUv = islandLocal.xz
                    / max(_IslandWorldSize, 0.001) + 0.5;
                if (any(islandUv < 0.0) || any(islandUv > 1.0))
                {
                    return fixed4(0.0, 1.0, 0.0, 1.0);
                }
                return tex2D(_SeaMask, islandUv);
            }
        ENDHLSL

        Pass
        {
            HLSLPROGRAM
            #pragma vertex vert_img
            #pragma fragment Fragment
            #pragma target 3.5
            fixed4 Fragment(v2f_img input) : SV_Target
            {
                half4 seaMask = SampleSeaMask(input.uv);
                half depthAllowance = pow(
                    saturate((1.0h - seaMask.r) * MotuSeaMaskDepthMetres
                        / MotuOceanAttenuationDepthMetres),
                    max(_DepthAllowancePower, 0.001));
                half distanceAllowance = pow(
                    saturate(seaMask.g * MotuSeaMaskLandDistanceMetres
                        / MotuOceanAttenuationDistanceMetres),
                    max(_DistanceAllowancePower, 0.001));
                half riverCarveAllowance = saturate(1.0h - seaMask.b);
                half allowance = min(depthAllowance, distanceAllowance)
                    * riverCarveAllowance;
                // Preserve linear metres for shore direction and phase. The
                // authored attenuation powers only shape ordinary wave strength.
                half onshoreGuide = min(seaMask.g, seaMask.a);
                return fixed4(
                    allowance,
                    saturate(onshoreGuide),
                    saturate(1.0h - seaMask.r),
                    riverCarveAllowance);
            }
            ENDHLSL
        }

        Pass
        {
            ColorMask R
            HLSLPROGRAM
            #pragma vertex vert_img
            #pragma fragment WallDistance
            #pragma target 3.5
            fixed4 WallDistance(v2f_img input) : SV_Target
            {
                return SampleSeaMask(input.uv).aaaa;
            }
            ENDHLSL
        }
    }
}
