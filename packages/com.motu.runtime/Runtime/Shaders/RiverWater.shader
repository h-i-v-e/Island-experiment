Shader "Motu/River Water"
{
    Properties
    {
        _RippleStrength ("Fine Ripple Strength", Range(0, 0.5)) = 0.1
        _SurfaceRoughness ("Surface Roughness", Range(0.04, 0.6)) = 0.18
        _RapidRoughness ("Rapids Roughness", Range(0, 0.4)) = 0.18
        _AbsorptionCoefficients ("RGB Absorption (per metre)", Vector) = (0.32, 0.09, 0.16, 0)
        _AbsorptionStrength ("Absorption Strength", Range(0, 4)) = 1
        _FoamWorldSize ("Foam Patch Width (metres)", Float) = 0.7
        _WaterfallFlowSpeed ("Waterfall Flow Speed (metres/second)", Float) = 9
        _FoamStretch ("Foam Downstream Stretch", Range(1, 8)) = 3
        _Color ("Water Colour", Color) = (0.03, 0.28, 0.55, 1)
        [NoScaleOffset] _NoiseTex ("River Noise", 2D) = "black" {}
        _CoarseNoiseWorldSize ("Broad Ripple Wavelength (metres)", Float) = 1.2
        _FineNoiseWorldSize ("Fine Ripple Wavelength (metres)", Float) = 0.65
        _CoarseFlowSpeed ("Broad Flow Speed (metres/second)", Float) = 0.8
        _FineFlowSpeed ("Fine Flow Speed (metres/second)", Float) = 1.4
        _WorldSize ("World Size", Float) = 2000
        [HideInInspector] _ShallowOpacity ("Shallow Opacity", Range(0, 1)) = 0.25
        [HideInInspector] _OpacityDepth ("Full Opacity Depth", Float) = 5
        _SeaColor ("Sea Colour", Color) = (0.03, 0.28, 0.55, 1)
        _EstuaryBlendHeight ("Estuary Blend Height (metres)", Float) = 2
        _SeaLevel ("Sea Level", Float) = 0
        _ReflectionColor ("Sky Reflection", Color) = (0.49, 0.68, 0.82, 1)
        _ReflectionHorizonColor ("Horizon Reflection", Color) = (0.68, 0.79, 0.88, 1)
        _ReflectionStrength ("Reflection Strength", Range(0, 1)) = 0.45
        [HideInInspector] _ReflectionFresnelPower ("Reflection Fresnel Power", Range(1, 8)) = 4
        _SunGlintStrength ("Sun Glint Strength", Range(0, 2)) = 0.55
        [HideInInspector] _SunGlintSharpness ("Sun Glint Sharpness", Range(8, 256)) = 128
        [HideInInspector] _WaterSkyExposure ("Water Sky Exposure", Range(0, 1)) = 1
        _RefractionStrength ("Underwater Distortion", Range(0, 0.03)) = 0.012
        _RefractionDepth ("Full Distortion Depth (metres)", Float) = 0.6
        [HideInInspector] _PlanarReflectionWeight ("Planar Reflection Weight", Range(0, 1)) = 1
        _PlanarReflectionDistortion ("Reflection Ripple Distortion", Range(0, 0.03)) = 0.006
        _WhitewaterStrength ("Whitewater Strength", Range(0, 1)) = 0.9
        _WhitewaterSlopeStart ("Whitewater Slope Start", Range(0, 1)) = 0.05
        _WhitewaterSlopeFull ("Whitewater Slope Full", Range(0, 1)) = 0.55
        _WaterfallBackFoam ("Waterfall Rear Foam", Range(0, 1)) = 0.6
    }

    SubShader
    {
        Tags { "RenderPipeline"="UniversalPipeline" "Queue"="Transparent+10" "RenderType"="Transparent" }
        Blend SrcAlpha OneMinusSrcAlpha
        // Refraction already composites opaque scene colour and returns alpha 1.
        // Keep the nearest water sheet instead of overwriting it in mesh order.
        ZWrite On
        Cull Off



        Pass
        {
            Tags { "LightMode"="UniversalForwardOnly" }

            HLSLPROGRAM
            #pragma vertex Vertex
            #pragma fragment Fragment
            #pragma target 3.5
            #pragma multi_compile_fog
            #pragma multi_compile _ _MAIN_LIGHT_SHADOWS _MAIN_LIGHT_SHADOWS_CASCADE _MAIN_LIGHT_SHADOWS_SCREEN
            #pragma multi_compile_fragment _ _SHADOWS_SOFT
            #pragma multi_compile _ _ADDITIONAL_LIGHTS
            #pragma multi_compile_fragment _ _ADDITIONAL_LIGHT_SHADOWS

            #include "WaterCommon.cginc"
            #include "WaterOptics.cginc"
            #include "RiverSurface.cginc"

            struct VertexInput
            {
                float4 vertex : POSITION;
                float3 normal : NORMAL;
                float2 riverUv : TEXCOORD0;
            };

            struct VertexOutput
            {
                float4 pos : SV_POSITION;
                float brightness : TEXCOORD0;
                float3 worldNormal : TEXCOORD1;
                float2 riverUv : TEXCOORD2;
                float4 screenPosition : TEXCOORD3;
                float surfaceEyeDepth : TEXCOORD4;
                float3 worldPosition : TEXCOORD5;
                UNITY_FOG_COORDS(6)
                float3 islandLocalPosition : TEXCOORD7;
                float4 grabPosition : TEXCOORD8;
                SHADOW_COORDS(9)
            };

            float _WorldSize;
            fixed4 _SeaColor;
            float _EstuaryBlendHeight;
            float _SeaLevel;
            half _WhitewaterStrength;
            half _WhitewaterSlopeStart;
            half _WhitewaterSlopeFull;
            half _WaterfallBackFoam;

            VertexOutput Vertex(VertexInput input)
            {
                VertexOutput output;
                output.pos = UnityObjectToClipPos(input.vertex);
                float3 normal = UnityObjectToWorldNormal(input.normal);
                output.worldNormal = normal;
                output.riverUv = input.riverUv;
                output.screenPosition = ComputeScreenPos(output.pos);
                output.grabPosition = ComputeScreenPos(output.pos);
                output.surfaceEyeDepth = -UnityObjectToViewPos(input.vertex).z;
                output.worldPosition = mul(unity_ObjectToWorld, input.vertex).xyz;
                output.islandLocalPosition = mul(
                    _IslandWorldToLocal,
                    float4(output.worldPosition, 1.0)).xyz;
                output.brightness = 0.72
                    + 0.28 * saturate(dot(
                        normal,
                        normalize(float3(0.3, 1.0, 0.2))));
                TRANSFER_SHADOW_WPOS(output, output.worldPosition);
                UNITY_TRANSFER_FOG(output, output.pos);
                return output;
            }

            float4 Fragment(VertexOutput input) : SV_Target
            {
                // The native lake chart encodes island X as -1 - X. Its planar
                // coordinates keep ripples and refraction fixed over the basin.
                bool standingWater = input.riverUv.x < -0.5;
                float2 waterUv = input.riverUv;
                waterUv.x = standingWater ? -1.0 - waterUv.x : waterUv.x;
                float2 riverMetres = waterUv * _WorldSize;
                float flowTime = standingWater ? 0.0 : _Time.y;
                half flowWeight = standingWater ? 0.0h : 1.0h;
                float3 viewDirection = normalize(
                    _WorldSpaceCameraPos.xyz - input.worldPosition);
                float3 worldNormal = MotuFacingWaterNormal(
                    input.worldNormal,
                    viewDirection);
                UNITY_LIGHT_ATTENUATION(
                    shadowAttenuation,
                    input,
                    input.worldPosition);
                half verticalAlignment = abs(normalize(input.worldNormal).y);
                half normalDeviation = 1.0h - verticalAlignment;
                half fineSlopeWhitewater = smoothstep(
                    _WhitewaterSlopeStart,
                    max(_WhitewaterSlopeFull, _WhitewaterSlopeStart + 0.001h),
                    normalDeviation) * flowWeight;
                float roughness;
                float3 detailNormal = MotuRiverDetailNormal(input.worldPosition, input.worldNormal,
                    riverMetres, flowTime, fineSlopeWhitewater, roughness);
                worldNormal = MotuFacingWaterNormal(detailNormal, viewDirection);
                float waterDepth = MotuWaterDepth(
                    input.screenPosition,
                    input.surfaceEyeDepth);
                float heightAboveSea = max(
                    input.islandLocalPosition.y - _SeaLevel,
                    0.0);
                half estuaryWeight = flowWeight * (1.0h - smoothstep(
                    0.0,
                    max(_EstuaryBlendHeight, 0.001),
                    heightAboveSea));

                half whitewater = saturate(MotuRiverFoam(riverMetres, flowTime,
                    fineSlopeWhitewater) * _WhitewaterStrength) * flowWeight;
                // A foamy rear curtain disguises the thin sheet from behind.
                // Keep its moving pattern and fade the veil out at grazing
                // angles and along the flat river above/below the fall.
                half rearFacing = smoothstep(0.05h, 0.3h,
                    -dot(normalize(input.worldNormal), viewDirection));
                half rearFoam = saturate(_WaterfallBackFoam)
                    * fineSlopeWhitewater * rearFacing;
                whitewater = lerp(whitewater, 1.0h, rearFoam);

                half horizontalSurface = smoothstep(.65h, .96h, verticalAlignment);

                MotuCloudLighting cloud = MotuCloudSurfaceLighting(input.worldPosition);
                fixed3 waterIllumination = MotuWaterIllumination(
                    worldNormal,
                    input.worldPosition,
                    shadowAttenuation,
                    0.12h,
                    cloud);
                fixed3 waterBody = lerp(
                    _Color.rgb,
                    _SeaColor.rgb,
                    estuaryWeight)
                    * input.brightness
                    * waterIllumination;
                float2 ripple = mul((float3x3)UNITY_MATRIX_V,
                    detailNormal - normalize(input.worldNormal)).xy;
                float2 refractionRipple = ripple + MotuRiverDepthDistortion(riverMetres,
                    flowTime, fineSlopeWhitewater);
                float pathLength;
                float3 refracted = MotuWaterRefractDepthSafe(input.grabPosition, input.screenPosition,
                    input.surfaceEyeDepth, waterDepth, worldNormal, viewDirection, refractionRipple, pathLength);
                // The shared reflection camera mirrors sea level, not uphill rivers
                // or vertical waterfalls. Restrict it to the flat estuary surface.
                float planarWeight = flowWeight * horizontalSurface
                    * (1 - smoothstep(0, .25, heightAboveSea));
                float3 water = MotuWaterShadeOptics(waterBody, refracted, pathLength,
                    worldNormal, viewDirection, input.worldPosition, ripple, roughness,
                    shadowAttenuation, cloud, planarWeight);
                fixed3 foamColour = MotuWaterIllumination(
                    worldNormal,
                    input.worldPosition,
                    shadowAttenuation,
                    0.35h,
                    cloud);
                float4 result = float4(lerp(water, foamColour, whitewater), 1);
                UNITY_APPLY_FOG(input.fogCoord, result);
                return result;
            }
            ENDHLSL
        }
    }
}
