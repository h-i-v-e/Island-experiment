Shader "Motu/TownBuilding"
{
    Properties
    {
        [MainTexture] _BaseMap("Albedo", 2D) = "white" {}
        [MainColor] _BaseColor("Colour", Color) = (1,1,1,1)
        _NormalMap("Normal", 2D) = "bump" {}
        _Masks("Occlusion Roughness Metal", 2D) = "white" {}
        [HideInInspector] _UseMasks("Use Native Masks", Float) = 0
        _Roughness("Roughness", Range(0,1)) = 0.75
        _Metallic("Metallic", Range(0,1)) = 0
        _Cutoff("Alpha Cutoff", Range(0,1)) = 0.001
        [HideInInspector] _UseGrubCoordinates("Native Support Coordinates", Float) = 0
        [HideInInspector] _Grub0("Weathering Strengths", Vector) = (0,0,1.5,1.25)
        [HideInInspector] _Grub1("Weathering Dirt", Vector) = (0.075,0.055,0.035,1)
        [HideInInspector] _Grub2("Weathering Moss", Vector) = (0.07,0.115,0.025,1)
        [HideInInspector] _Grub3("Weathering Offset", Vector) = (0,0,0,0)
        [HideInInspector] _Grub4("Weathering Fine Noise", Vector) = (0.18,0.35,0,0)
        [HideInInspector] _PierSeaLevel("Pier Mean Sea Level", Float) = 0
        [HideInInspector] _SrcBlend("Source Blend", Float) = 1
        [HideInInspector] _DstBlend("Destination Blend", Float) = 0
        [HideInInspector] _ZWrite("Depth Write", Float) = 1
    }
    SubShader
    {
        Tags { "RenderPipeline"="UniversalPipeline" "RenderType"="Opaque" }
        Pass
        {
            Name "ForwardLit"
            Tags { "LightMode"="UniversalForward" }
            Blend [_SrcBlend] [_DstBlend]
            ZWrite [_ZWrite]
            Cull Off
            HLSLPROGRAM
            #pragma target 3.5
            #pragma vertex Vert
            #pragma fragment Frag
            #pragma multi_compile_instancing
            #pragma multi_compile_fog
            #pragma multi_compile_local _ _PIER_STONE
            #pragma multi_compile _ _MAIN_LIGHT_SHADOWS _MAIN_LIGHT_SHADOWS_CASCADE _MAIN_LIGHT_SHADOWS_SCREEN
            #pragma multi_compile_fragment _ _SHADOWS_SOFT
            #pragma multi_compile _ _ADDITIONAL_LIGHTS
            #include "Packages/com.unity.render-pipelines.universal/ShaderLibrary/Core.hlsl"
            #include "Packages/com.unity.render-pipelines.universal/ShaderLibrary/Lighting.hlsl"
            TEXTURE2D(_BaseMap); SAMPLER(sampler_BaseMap);
            TEXTURE2D(_NormalMap); SAMPLER(sampler_NormalMap);
            TEXTURE2D(_Masks); SAMPLER(sampler_Masks);
            CBUFFER_START(UnityPerMaterial)
                float4 _BaseMap_ST, _BaseColor;
                float _Cutoff, _UseGrubCoordinates, _UseMasks, _Roughness, _Metallic;
                float4 _Grub0, _Grub1, _Grub2, _Grub3, _Grub4;
                float _PierSeaLevel;
            CBUFFER_END
            struct Attributes { float4 positionOS:POSITION; float3 normalOS:NORMAL; float2 uv:TEXCOORD0; float3 grub:TEXCOORD1; UNITY_VERTEX_INPUT_INSTANCE_ID };
            struct Varyings
            {
                float4 positionCS : SV_POSITION;
                float3 positionWS : TEXCOORD0;
                float3 normalWS : TEXCOORD1;
                float2 uv : TEXCOORD2;
                float3 grub : TEXCOORD3;
                half fog : TEXCOORD4;
                UNITY_VERTEX_INPUT_INSTANCE_ID
                UNITY_VERTEX_OUTPUT_STEREO
            };
            Varyings Vert(Attributes input)
            {
                Varyings output = (Varyings)0;
                UNITY_SETUP_INSTANCE_ID(input);
                UNITY_TRANSFER_INSTANCE_ID(input, output);
                UNITY_INITIALIZE_VERTEX_OUTPUT_STEREO(output);
                output.positionWS = TransformObjectToWorld(input.positionOS.xyz);
                output.positionCS = TransformWorldToHClip(output.positionWS);
                output.normalWS = TransformObjectToWorldNormal(input.normalOS);
                output.uv = TRANSFORM_TEX(input.uv, _BaseMap);
                output.grub = lerp(input.positionOS.xyz, input.grub, _UseGrubCoordinates);
                output.fog = ComputeFogFactor(output.positionCS.z);
                return output;
            }
            float GrubHash(int3 cell)
            {
                uint3 p = asuint(cell);
                uint h = p.x * 1597334677u ^ p.y * 3812015801u ^ p.z * 2798796415u;
                h = (h ^ (h >> 16u)) * 2146121005u;
                h = (h ^ (h >> 15u)) * 2221713035u;
                return float((h ^ (h >> 16u)) & 16777215u) / 16777215.0;
            }
            float GrubNoise(float3 p)
            {
                int3 cell = int3(floor(p));
                float3 f = frac(p), t = f*f*(3-2*f);
                float a = lerp(GrubHash(cell), GrubHash(cell+int3(1,0,0)), t.x);
                float b = lerp(GrubHash(cell+int3(0,1,0)), GrubHash(cell+int3(1,1,0)), t.x);
                float c = lerp(GrubHash(cell+int3(0,0,1)), GrubHash(cell+int3(1,0,1)), t.x);
                float d = lerp(GrubHash(cell+int3(0,1,1)), GrubHash(cell+int3(1,1,1)), t.x);
                return lerp(lerp(a,b,t.y), lerp(c,d,t.y), t.z);
            }
            float GrubLayers(float3 p)
            {
                float broad = GrubNoise(p / _Grub0.w + _Grub3.xyz);
                float fine = GrubNoise(p / _Grub4.x + _Grub3.xyz + float3(17.3,4.2,11.1));
                return lerp(smoothstep(0.25,0.75,broad), smoothstep(0.25,0.75,fine), _Grub4.y);
            }
            half3 Weathered(float3 position, float3 normal, half3 albedo)
            {
                float influence = 2.0 / (1.0 + exp2(position.y / _Grub0.z));
                position.z = -position.z;
                float dirt = saturate(_Grub0.x * saturate(influence * GrubLayers(position)));
                float mossPatch = smoothstep(0.4,0.75,GrubLayers(position+float3(21.4,8.7,14.2)));
                float moss = saturate(_Grub0.y * saturate(influence*mossPatch) * smoothstep(0.35,0.85,normal.y));
                return lerp(lerp(albedo, _Grub1.rgb, dirt), _Grub2.rgb, moss);
            }
#if defined(_PIER_STONE)
            float PierStoneRelief(float3 position)
            {
                // Rough continuous stone foundation recipe, sampled in 3D at six cells per metre.
                float3 cells = position * 6.0 + float3(13.0, 250.0, 0.0);
                float footprint = max(length(ddx(cells)), length(ddy(cells)));
                float amplitude = 0.008;
                float relief = 0;
                [unroll] for (int octave = 0; octave < 5; octave++)
                {
                    float visible = 1 - smoothstep(0.2, 0.6, footprint);
                    relief += (2 * GrubNoise(cells) - 1) * amplitude * visible;
                    cells = cells * 2.0 + float3(4.7, 3.1, 11.3);
                    footprint *= 2.0;
                    amplitude *= 0.5;
                }
                return relief;
            }
            half3 PierStoneAlbedo(float relief)
            {
                float shade = saturate(0.5 + relief / 0.016);
                half3 palette = lerp(half3(0.24, 0.25, 0.245), half3(0.23, 0.24, 0.235), shade * 0.16);
#if defined(UNITY_COLORSPACE_GAMMA)
                palette = LinearToSRGB(palette);
#endif
                return palette;
            }
            float3 PierStoneNormal(float3 normal, float3 positionWS, float relief)
            {
                float3 dx = ddx(positionWS), dy = ddy(positionWS);
                float3 r1 = cross(dy, normal), r2 = cross(normal, dx);
                float determinant = dot(dx, r1);
                float3 gradient = sign(determinant) * (r1 * ddx(relief) + r2 * ddy(relief));
                return normalize(max(abs(determinant), 1e-12) * normal - 1.25 * gradient);
            }
            float2 PierWaterline(float height)
            {
                float dampness = 1 - smoothstep(0.0, 0.85, height);
                float depth = 1 - smoothstep(-2.0, 0.0, height);
                return float2((1 - 0.45 * dampness) * (1 - 0.34 * depth), dampness * step(0.0, height));
            }
#endif
            half4 Frag(Varyings input, bool frontFace:SV_IsFrontFace):SV_Target
            {
                UNITY_SETUP_INSTANCE_ID(input);
                float3 normal = normalize(input.normalWS) * (frontFace ? 1 : -1);
#if defined(_PIER_STONE)
                float3 grubPosition = input.positionWS;
                grubPosition.y -= _PierSeaLevel;
                float relief = PierStoneRelief(grubPosition);
                half4 albedo = half4(PierStoneAlbedo(relief), 1);
                half3 masks = half3(1, 220.0 / 255.0, 0);
                normal = PierStoneNormal(normal, input.positionWS, relief);
#else
                float3 grubPosition = input.grub;
                half4 albedo = SAMPLE_TEXTURE2D(_BaseMap, sampler_BaseMap, input.uv) * _BaseColor;
                clip(albedo.a - _Cutoff);
                half3 masks = lerp(half3(1, _Roughness, _Metallic), SAMPLE_TEXTURE2D(_Masks, sampler_Masks, input.uv).rgb, _UseMasks);
                float3 dp1 = ddx(input.positionWS), dp2 = ddy(input.positionWS);
                // The atlas V flip selects the right image row. Its normals still use the native UV basis.
                float2 uvOrientation = sign(_BaseMap_ST.xy);
                float2 duv1 = ddx(input.uv) * uvOrientation, duv2 = ddy(input.uv) * uvOrientation;
                float3 t = cross(dp2, normal) * duv1.x + cross(normal, dp1) * duv2.x;
                float3 b = cross(dp2, normal) * duv1.y + cross(normal, dp1) * duv2.y;
                float inverseScale = rsqrt(max(max(dot(t,t), dot(b,b)), 1e-10));
                // Native maps store ordinary RGB tangent-space normals, not Unity DXT5nm.
                float3 tangentNormal = SAMPLE_TEXTURE2D(_NormalMap, sampler_NormalMap, input.uv).xyz * 2 - 1;
                normal = normalize(t * inverseScale * tangentNormal.x + b * inverseScale * tangentNormal.y + normal * tangentNormal.z);
#endif
                InputData lighting = (InputData)0;
                lighting.positionWS = input.positionWS;
                lighting.normalWS = normal;
                lighting.viewDirectionWS = GetWorldSpaceNormalizeViewDir(input.positionWS);
                lighting.shadowCoord = TransformWorldToShadowCoord(input.positionWS);
                lighting.bakedGI = SampleSH(normal);
                lighting.normalizedScreenSpaceUV = GetNormalizedScreenSpaceUV(input.positionCS);
                lighting.shadowMask = half4(1,1,1,1);
                SurfaceData surface = (SurfaceData)0;
                surface.albedo = Weathered(grubPosition, normal, albedo.rgb);
                surface.metallic = masks.b;
                surface.smoothness = 1 - masks.g;
                surface.normalTS = half3(0,0,1);
                surface.occlusion = masks.r;
                surface.alpha = albedo.a;
#if defined(_PIER_STONE)
                float2 waterline = PierWaterline(grubPosition.y);
                surface.albedo *= waterline.x;
                surface.smoothness = lerp(surface.smoothness, 0.62, waterline.y);
#endif
                half4 colour = UniversalFragmentPBR(lighting, surface);
                return half4(MixFog(colour.rgb, input.fog), colour.a);
            }
            ENDHLSL
        }
        Pass
        {
            Name "ShadowCaster"
            Tags { "LightMode"="ShadowCaster" }
            ZWrite On ZTest LEqual ColorMask 0 Cull Off
            HLSLPROGRAM
            #pragma target 3.5
            #pragma vertex ShadowVert
            #pragma fragment ShadowFrag
            #pragma multi_compile_instancing
            #pragma multi_compile_local _ _PIER_STONE
            #include "Packages/com.unity.render-pipelines.universal/ShaderLibrary/Core.hlsl"
            TEXTURE2D(_BaseMap); SAMPLER(sampler_BaseMap);
            CBUFFER_START(UnityPerMaterial)
                float4 _BaseMap_ST, _BaseColor;
                float _Cutoff, _UseGrubCoordinates, _UseMasks, _Roughness, _Metallic;
                float4 _Grub0, _Grub1, _Grub2, _Grub3, _Grub4;
                float _PierSeaLevel;
            CBUFFER_END
            struct Attributes { float4 positionOS:POSITION; float2 uv:TEXCOORD0; UNITY_VERTEX_INPUT_INSTANCE_ID };
            struct Varyings { float4 positionCS:SV_POSITION; float2 uv:TEXCOORD0; UNITY_VERTEX_INPUT_INSTANCE_ID };
            Varyings ShadowVert(Attributes input)
            {
                Varyings output = (Varyings)0;
                UNITY_SETUP_INSTANCE_ID(input); UNITY_TRANSFER_INSTANCE_ID(input, output);
                output.positionCS = TransformObjectToHClip(input.positionOS.xyz);
                output.uv = TRANSFORM_TEX(input.uv, _BaseMap);
                return output;
            }
            half4 ShadowFrag(Varyings input):SV_Target
            {
                UNITY_SETUP_INSTANCE_ID(input);
#if !defined(_PIER_STONE)
                clip(SAMPLE_TEXTURE2D(_BaseMap, sampler_BaseMap, input.uv).a * _BaseColor.a - _Cutoff);
#endif
                return 0;
            }
            ENDHLSL
        }
    }
}
