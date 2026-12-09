#ifndef MOTU_OCEAN_WAVES_INCLUDED
#define MOTU_OCEAN_WAVES_INCLUDED

#include "WeatherWindCommon.cginc"
#include "SeaMaskCommon.cginc"
#include "OceanIslandShelter.cginc"

// Query shaders may sample neighbouring times. Rendering keeps the exact
// integrated phases and wind offset; these hooks compile away in surface passes.
#ifndef MOTU_OCEAN_SAMPLE_PATTERN
#define MOTU_OCEAN_SAMPLE_PATTERN(pattern, speed) pattern
#endif
#ifndef MOTU_OCEAN_SAMPLE_ONSHORE_PHASE
#define MOTU_OCEAN_SAMPLE_ONSHORE_PHASE _OnshoreWavePhase
#endif
#ifndef MOTU_OCEAN_SAMPLE_WIND_POSITION
#define MOTU_OCEAN_SAMPLE_WIND_POSITION(position) MotuWindAdvectedPosition(position)
#endif

sampler2D _WaveAttenuationTex;
sampler2D _WaveOnshoreTex;
sampler2D _WaveWallDistanceTex;
sampler2D _NoiseTex;
float4 _WaveAttenuationWorldRect;
float4 _OceanWave0;
float4 _OceanWave1;
float4 _OceanWave2;
float4 _OceanWave3;
float4 _OceanWaveSpeeds;
// XY direction and Z wavelength are fixed during a transition; W is the
// CPU-integrated phase in radians. Both normals and geometry use these banks.
float4 _OceanWaveFrom0;
float4 _OceanWaveFrom1;
float4 _OceanWaveFrom2;
float4 _OceanWaveFrom3;
float4 _OceanWaveTo0;
float4 _OceanWaveTo1;
float4 _OceanWaveTo2;
float4 _OceanWaveTo3;
float _OceanWaveTransition;
float _OnshoreWavePhase;
float4 _OceanFoamTravel;
float4 _OceanWaveChoppiness;
float _GeometricWaves;
float _WaveFadeStart;
float _WaveFadeEnd;
float4 _OceanGeometryLod;
float _WaveNoiseWorldSize;
float _WaveDomainWarp;
float _WaveAmplitudeVariation;
float4 _WhitecapColour;
float _WhitecapStrength;
float _WhitecapHeightThreshold;
float _WhitecapSlopeThreshold;
float _WhitecapCoverage;
float _WhitecapNoiseWorldSize;
float _WhitecapFullWindSpeed;
float _WhitecapDistortionScale;
float _WhitecapDistortionStrength;
float _WhitecapDistortionSpeed;
float _OnshoreWaveEnabled;
float4 _OnshoreWaveParameters;
float4 _OnshoreWaveBreaking;

float4 MotuOceanCoastalData(float2 worldPosition)
{
    float2 uv = (worldPosition - _WaveAttenuationWorldRect.xy)
        * _WaveAttenuationWorldRect.zw;
    float inside = step(0.0, uv.x)
        * step(0.0, uv.y)
        * step(uv.x, 1.0)
        * step(uv.y, 1.0);
    float4 coastalData = tex2Dlod(
        _WaveAttenuationTex,
        float4(saturate(uv), 0.0, 0.0));
    return lerp(float4(1.0, 1.0, 1.0, 1.0), coastalData, inside);
}

float MotuOceanWaveAttenuation(float2 worldPosition)
{
    return MotuOceanCoastalData(worldPosition).r;
}

float MotuOceanMaximumWaveHeight()
{
    float directionalAmplitude = (
        max(_OceanWave0.w, 0.0)
        + max(_OceanWave1.w, 0.0)
        + max(_OceanWave2.w, 0.0)
        + max(_OceanWave3.w, 0.0))
        * (1.0 + saturate(_WaveAmplitudeVariation));
    float onshoreAmplitude = max(_OnshoreWaveParameters.y, 0.0)
        * saturate(_OnshoreWaveEnabled);
    float weatherScale = max(_MotuWeatherWind.w, 0.0);
    float maximumChoppiness = max(
        max(_OceanWaveChoppiness.x, _OceanWaveChoppiness.y),
        max(_OceanWaveChoppiness.z, _OceanWaveChoppiness.w));
    maximumChoppiness = max(
        maximumChoppiness,
        saturate(_OnshoreWaveParameters.w));
    return max(
        (directionalAmplitude + onshoreAmplitude) * weatherScale
            * (1.0 + 0.22 * saturate(maximumChoppiness)),
        0.001);
}

float MotuOceanDirectionalEnvelope()
{
    float4 amplitudes = max(float4(_OceanWave0.w, _OceanWave1.w, _OceanWave2.w, _OceanWave3.w), 0.0);
    return dot(amplitudes * (1.0 + .22 * saturate(_OceanWaveChoppiness)), float4(1, 1, 1, 1))
        * (1.0 + saturate(_WaveAmplitudeVariation));
}

float MotuOceanSquallActivity(float2 worldPosition)
{
    return 1.0 - rcp(MotuSquallWindMultiplier(worldPosition));
}

float MotuOceanSquallGain(float2 worldPosition)
{
    // A local storm must still raise the sea when ambient weather reaches its
    // ordinary height cap. Keep this response separate from vegetation.
    return sqrt(MotuSquallWindMultiplier(worldPosition));
}

float MotuOceanSquallChopEnvelope(float2 worldPosition)
{
    return MotuOceanDirectionalEnvelope() * max(_MotuWeatherWind.w, 0.0)
        * .20 * MotuOceanSquallActivity(worldPosition);
}

float MotuOceanMaximumWaveHeight(float2 worldPosition)
{
    return (MotuOceanMaximumWaveHeight() + MotuOceanSquallChopEnvelope(worldPosition))
        * MotuOceanSquallGain(worldPosition);
}

float MotuOceanDepthWaveScale(float4 coastalData)
{
    // The depth channel covers 0-10 m. Retain this conservative limit in
    // deeper water so large troughs cannot expose the seabed near shore.
    float waterDepth = saturate(coastalData.b) * MotuSeaMaskDepthMetres;
    return saturate(waterDepth / MotuOceanMaximumWaveHeight());
}

float MotuOceanDepthWaveScale(float4 coastalData, float2 worldPosition)
{
    float waterDepth = saturate(coastalData.b) * MotuSeaMaskDepthMetres;
    return saturate(waterDepth / MotuOceanMaximumWaveHeight(worldPosition));
}

float MotuOceanApplySquall(float2 worldPosition,
    inout float3 displacement, inout float2 heightDerivative, inout float crestCurvature)
{
    float multiplier = MotuSquallWindMultiplier(worldPosition);
    float gain = sqrt(multiplier);
    float2 multiplierGradient = MotuSquallWindMultiplierGradient(worldPosition);
    float2 gainGradient = multiplierGradient * (.5 / gain);
    [branch]
    if (dot(gainGradient, gainGradient) > 0.0)
    {
        // The actual shared depth factor is depth / (ambient envelope * gain).
        // Where it clamps the waves, gain cancels from the final height too.
        if (MotuOceanDepthWaveScale(MotuOceanCoastalData(worldPosition), worldPosition) < 1.0)
        {
            gainGradient = 0.0;
            // Differentiate the depth-limited envelope too: the storm's short
            // wind waves change its shape even when depth caps the height.
            float chopEnvelope = MotuOceanSquallChopEnvelope(worldPosition);
            float envelope = MotuOceanMaximumWaveHeight() + chopEnvelope;
            float2 activityGradient = multiplierGradient / (multiplier * multiplier);
            heightDerivative -= displacement.y * activityGradient
                * (MotuOceanDirectionalEnvelope() * max(_MotuWeatherWind.w, 0.0) * .20 / max(envelope, .001));
        }
    }
    heightDerivative = heightDerivative * gain
        + displacement.y * gainGradient;
    displacement *= gain;
    crestCurvature *= gain;
    return gain;
}

void MotuOceanApplyIslandShelter(float2 worldPosition,
    inout float3 displacement, inout float2 heightDerivative,
    inout float crestCurvature)
{
    float scale = MotuOceanShelterWaveScale(worldPosition);
    // Differentiate h(x)*s(x), including the shelter gradient, so highlights
    // follow the same slowly flattening surface seen by geometry and physics.
    heightDerivative = heightDerivative * scale
        + displacement.y * MotuOceanShelterScaleGradient(worldPosition);
    displacement *= scale;
    crestCurvature *= scale;
}

float MotuOceanClampHeightEnvelope(float2 worldPosition)
{
    // Use the envelope of the rendered, depth-limited waves. Using the raw
    // weather amplitude here compresses the mask transition into a steep rim.
    float waterDepth = saturate(MotuOceanCoastalData(worldPosition).b) * MotuSeaMaskDepthMetres;
    return min(MotuOceanMaximumWaveHeight(worldPosition), waterDepth)
        * MotuOceanShelterWaveScale(worldPosition);
}

void MotuOceanOnshoreField(
    float2 worldPosition,
    out float2 onshoreDirection,
    out float influence,
    out float coastalCoordinate)
{
    float2 uv = (worldPosition - _WaveAttenuationWorldRect.xy)
        * _WaveAttenuationWorldRect.zw;
    float inside = step(0.0, uv.x)
        * step(0.0, uv.y)
        * step(uv.x, 1.0)
        * step(uv.y, 1.0);
    float4 packedField = tex2Dlod(
        _WaveOnshoreTex,
        float4(saturate(uv), 0.0, 0.0));
    onshoreDirection = normalize(
        packedField.rg * 2.0 - 1.0 + float2(1.0e-6, 0.0));
    influence = packedField.b
        * inside
        * saturate(_OnshoreWaveEnabled);
    coastalCoordinate = packedField.a;
}

void MotuEvaluateOnshoreBreakerShape(
    float phase,
    float coastDistance,
    float wavelength,
    float waterDepth,
    out float height,
    out float distanceDerivative,
    out float breakerFoam,
    out float crestCurvature)
{
    static const float Pi = 3.14159265359;
    static const float TwoPi = 6.28318530718;
    static const float MinimumLeadingFraction = 0.04;
    float maximumSharpness = saturate(_OnshoreWaveBreaking.x);
    float sharpeningDistance = max(_OnshoreWaveBreaking.y, 0.25);
    // Distance only bounds where coastal breakers can form. Actual depth
    // controls the leading face as the same depth map reduces wave height.
    float bandStart = sharpeningDistance * 0.8;
    float bandWidth = max(sharpeningDistance - bandStart, 0.001);
    float distanceProgress = saturate((coastDistance - bandStart) / bandWidth);
    float coastalBand = 1.0 - smoothstep(bandStart, sharpeningDistance, coastDistance);
    float startDepth = clamp(_OnshoreWaveBreaking.z, 0.01, MotuSeaMaskDepthMetres);
    float fullDepth = clamp(_OnshoreWaveBreaking.w, 0.0, startDepth - 0.01);
    float shallowBreaking = 1.0 - smoothstep(fullDepth, startDepth, waterDepth);
    float shoreProximity = shallowBreaking * coastalBand;
    float proximityDerivative = -shallowBreaking * 6.0
        * distanceProgress * (1.0 - distanceProgress) / bandWidth;

    // At 0.5 the two faces reproduce an ordinary sine wave. Moving only the
    // leading fraction toward zero compresses the shore-facing rise while the
    // rear face expands to retain the complete wavelength.
    float leadingFraction = lerp(
        0.5,
        MinimumLeadingFraction,
        maximumSharpness * shoreProximity);
    float proximitySecondDerivative = -shallowBreaking * 6.0
        * (1.0 - 2.0 * distanceProgress) / (bandWidth * bandWidth)
        * step(bandStart, coastDistance) * step(coastDistance, sharpeningDistance);
    float leadingFractionSecondDerivative = (MinimumLeadingFraction - 0.5)
        * maximumSharpness * proximitySecondDerivative;
    float leadingFractionDerivative = (MinimumLeadingFraction - 0.5)
        * maximumSharpness
        * proximityDerivative;
    float cycle = frac(phase / TwoPi + 0.25);
    float cycleDerivative = 1.0 / max(wavelength, 1.0);
    float breakingStrength = maximumSharpness * shoreProximity;

    [flatten]
    if (cycle < leadingFraction)
    {
        float leadingProgress = cycle / leadingFraction;
        float angle = Pi * cycle / leadingFraction;
        float angleDerivative = Pi
            * (cycleDerivative * leadingFraction
                - cycle * leadingFractionDerivative)
            / (leadingFraction * leadingFraction);
        float angleSecondDerivative = Pi * (
            -cycle * leadingFractionSecondDerivative / (leadingFraction * leadingFraction)
            - 2.0 * angleDerivative / Pi * leadingFractionDerivative / leadingFraction);
        crestCurvature = -cos(angle) * angleDerivative * angleDerivative
            - sin(angle) * angleSecondDerivative;
        height = -cos(angle);
        distanceDerivative = sin(angle) * angleDerivative;
        breakerFoam = breakingStrength
            * smoothstep(0.55, 0.88, leadingProgress);
        return;
    }

    float rearFraction = 1.0 - leadingFraction;
    float rearProgress = (cycle - leadingFraction) / rearFraction;
    float rearProgressDerivative = (
        cycleDerivative * rearFraction
        + leadingFractionDerivative * (cycle - 1.0))
        / (rearFraction * rearFraction);
    float rearAngle = Pi * rearProgress;
    float rearProgressSecondDerivative = leadingFractionSecondDerivative
        * (cycle - 1.0) / (rearFraction * rearFraction)
        + 2.0 * rearProgressDerivative * leadingFractionDerivative / rearFraction;
    float rearAngleDerivative = Pi * rearProgressDerivative;
    crestCurvature = cos(rearAngle) * rearAngleDerivative * rearAngleDerivative
        + sin(rearAngle) * Pi * rearProgressSecondDerivative;
    height = cos(rearAngle);
    distanceDerivative = -sin(rearAngle)
        * Pi
        * rearProgressDerivative;
    breakerFoam = breakingStrength
        * (1.0 - smoothstep(0.0, 0.12, rearProgress));
}

// Existing geometry/foam callers discard curvature; shader optimization removes
// the extra derivative work when it is not consumed.
void MotuEvaluateOnshoreBreakerShape(float phase, float coastDistance, float wavelength,
    float waterDepth, out float height, out float distanceDerivative, out float breakerFoam)
{
    float unusedCurvature;
    MotuEvaluateOnshoreBreakerShape(phase, coastDistance, wavelength, waterDepth,
        height, distanceDerivative, breakerFoam, unusedCurvature);
}

void MotuAccumulateOnshoreWave(
    float2 onshoreDirection,
    float influence,
    float coastalCoordinate,
    float waterDepth,
    inout float3 displacement,
    inout float2 heightDerivative,
    out float breakerFoam,
    out float crestCurvature)
{
    float wavelength = max(_OnshoreWaveParameters.x, 1.0);
    float amplitude = max(_OnshoreWaveParameters.y, 0.0)
        * max(influence, 0.0)
        * max(_MotuWeatherWind.w, 0.0);
    float choppiness = saturate(_OnshoreWaveParameters.w);
    float waveNumber = 6.28318530718 / wavelength;

    // Decode linear distance so wavelength stays in metres as the coastal band
    // grows. Positive time travels towards coordinate 0 around bays/headlands.
    float coastDistance = saturate(coastalCoordinate) * MotuSeaMaskLandDistanceMetres;
    float phase = coastDistance * waveNumber + MOTU_OCEAN_SAMPLE_ONSHORE_PHASE;
    float waveSin;
    float waveCos;
    sincos(phase, waveSin, waveCos);
    float breakerHeight;
    float breakerDistanceDerivative;
    MotuEvaluateOnshoreBreakerShape(
        phase,
        coastDistance,
        wavelength,
        waterDepth,
        breakerHeight,
        breakerDistanceDerivative,
        breakerFoam,
        crestCurvature);
    // Foam follows breaking and wetness, not the depth-limited wave height.
    // Keep it on an existing incoming wave and fade the last film of water.
    breakerFoam *= smoothstep(0.0, 0.1, amplitude)
        * smoothstep(0.02, 0.15, waterDepth);
    float waveSinDouble = 2.0 * waveSin * waveCos;
    float waveCosDouble = waveCos * waveCos - waveSin * waveSin;
    float crestBias = choppiness * 0.22;
    crestCurvature = amplitude * (crestCurvature
        - 4.0 * crestBias * waveNumber * waveNumber * waveCosDouble);
    displacement.y += amplitude
        * (breakerHeight - crestBias * waveCosDouble);
    displacement.xz += onshoreDirection
        * (amplitude * choppiness * waveCos);
    heightDerivative += onshoreDirection
        * (amplitude
            * (breakerDistanceDerivative
                + 2.0 * crestBias * waveNumber * waveSinDouble));
}

float MotuOceanWaveResolution(float wavelength, float pixelFootprint)
{
    // Fade before the two-samples-per-cycle limit; zero footprint retains
    // the full wave field for the fine grid, buoyancy and foam simulation.
    return 1.0 - smoothstep(0.125, 0.5, pixelFootprint / max(wavelength, 0.25));
}

void MotuAccumulateOceanWave(
    float4 pattern,
    float baseAmplitude,
    float choppiness,
    float amplitudeScale,
    float contributionWeight,
    float2 worldPosition,
    float pixelFootprint,
    inout float unresolvedVariance,
    inout float3 displacement,
    inout float2 heightDerivative,
    inout float crestCurvature,
    out float componentHeight,
    out float2 componentHeightEnvelope)
{
    float2 direction = pattern.xy;
    float wavelength = max(pattern.z, 0.25);
    float weatherScale = max(_MotuWeatherWind.w, 0.0);
    float amplitude = max(baseAmplitude, 0.0)
        * max(amplitudeScale, 0.0)
        * weatherScale;
    float waveNumber = 6.28318530718 / wavelength;
    float phase = dot(direction, worldPosition) * waveNumber + pattern.w;
    float waveSin;
    float waveCos;
    sincos(phase, waveSin, waveCos);
    float waveSinDouble = 2.0 * waveSin * waveCos;
    float waveCosDouble = waveCos * waveCos - waveSin * waveSin;
    float crestBias = saturate(choppiness) * 0.22;
    // Negative second height derivative: convex crests positive, troughs
    // negative. Reuse the exact phase, amplitude variation and crest bias.
    // Like the existing slope, treat the noise amplitude/warp as locally constant.
    float resolved = MotuOceanWaveResolution(wavelength, pixelFootprint);
    float harmonicResolved = MotuOceanWaveResolution(wavelength * 0.5, pixelFootprint);
    float crestShape = waveSin * resolved - 4.0 * crestBias * waveCosDouble * harmonicResolved;
    amplitude *= contributionWeight;
    unresolvedVariance += amplitude * amplitude * waveNumber * waveNumber * 0.5
        * ((1.0 - resolved * resolved)
            + 4.0 * crestBias * crestBias * (1.0 - harmonicResolved * harmonicResolved));
    crestCurvature += amplitude * waveNumber * waveNumber * crestShape;
    componentHeight = amplitude * (waveSin * resolved - crestBias * waveCosDouble * harmonicResolved);
    componentHeightEnvelope = amplitude * float2(
        -resolved + crestBias * harmonicResolved,
        resolved + crestBias * harmonicResolved);
    displacement.y += componentHeight;
    displacement.xz += direction
        * (amplitude * saturate(choppiness) * waveCos * resolved);
    heightDerivative += direction
        * (amplitude * waveNumber
            * (waveCos * resolved + 2.0 * crestBias * waveSinDouble * harmonicResolved));
}

void MotuAccumulateOceanWave(float4 pattern, float baseAmplitude, float choppiness,
    float amplitudeScale, float contributionWeight, float2 worldPosition, float pixelFootprint,
    inout float unresolvedVariance, inout float3 displacement, inout float2 heightDerivative,
    inout float crestCurvature)
{
    float unusedHeight;
    float2 unusedEnvelope;
    MotuAccumulateOceanWave(pattern, baseAmplitude, choppiness, amplitudeScale,
        contributionWeight, worldPosition, pixelFootprint, unresolvedVariance,
        displacement, heightDerivative, crestCurvature, unusedHeight, unusedEnvelope);
}

void MotuAccumulateOceanWaveTransition(
    float4 outgoingPattern,
    float4 incomingPattern,
    float baseAmplitude,
    float choppiness,
    float amplitudeScale,
    float2 worldPosition,
    float pixelFootprint,
    inout float unresolvedVariance,
    inout float3 displacement,
    inout float2 heightDerivative,
    inout float crestCurvature,
    out float maximumHeight)
{
    float blend = saturate(_OceanWaveTransition);
    float componentHeight;
    float2 componentEnvelope;
    MotuAccumulateOceanWave(
        outgoingPattern, baseAmplitude, choppiness,
        amplitudeScale, 1.0 - blend, worldPosition, pixelFootprint, unresolvedVariance,
        displacement, heightDerivative, crestCurvature, componentHeight, componentEnvelope);
    [branch]
    if (blend > 0.0)
    {
        float incomingHeight;
        float2 incomingEnvelope;
        MotuAccumulateOceanWave(
            incomingPattern, baseAmplitude, choppiness,
            amplitudeScale, blend, worldPosition, pixelFootprint, unresolvedVariance,
            displacement, heightDerivative, crestCurvature, incomingHeight, incomingEnvelope);
        componentHeight += incomingHeight;
        componentEnvelope += incomingEnvelope;
    }
    maximumHeight = max(componentEnvelope.y, 0.0);
}

void MotuAccumulateOceanWaveTransition(float4 outgoingPattern, float4 incomingPattern,
    float baseAmplitude, float choppiness, float amplitudeScale, float2 worldPosition,
    float pixelFootprint, inout float unresolvedVariance, inout float3 displacement,
    inout float2 heightDerivative, inout float crestCurvature)
{
    float unusedMaximumHeight;
    MotuAccumulateOceanWaveTransition(outgoingPattern, incomingPattern,
        baseAmplitude, choppiness, amplitudeScale, worldPosition, pixelFootprint,
        unresolvedVariance, displacement, heightDerivative, crestCurvature, unusedMaximumHeight);
}

float MotuOceanWaveAmplitudeScale(
    float2 windAdvectedPosition,
    float wavelength,
    float longestWavelength,
    float2 noiseOffset)
{
    // Keep the same number of noise patches per crest spacing in every band:
    // broad swell gets broad height variation, short waves get finer variation.
    // Sample the unwarped world field so moving/recentering the mesh cannot
    // move the patches, and use offsets to decorrelate the four wave bands.
    float noiseWorldSize = max(_WaveNoiseWorldSize, 256.0)
        * max(wavelength, 0.25) / longestWavelength;
    float noise = tex2Dlod(
        _MotuWindNoise,
        float4(windAdvectedPosition / noiseWorldSize + noiseOffset, 0.0, 0.0)).r;
    return 1.0 + (noise * 2.0 - 1.0) * saturate(_WaveAmplitudeVariation);
}

float2 MotuOceanDomainWarp(float2 windAdvectedPosition)
{
    float2 uv = windAdvectedPosition / max(_WaveNoiseWorldSize, 256.0);
    // Blue has eight coherent cells per repeat; red/green have 64. Use blue
    // for bends spanning hundreds of metres, with just a little local detail.
    // Rotate and rescale the second axis so the two bends do not tile together.
    float2 crossedUv = float2(uv.x * 0.8 - uv.y * 0.6,
        uv.x * 0.6 + uv.y * 0.8) * 0.61 + float2(0.371, 0.619);
    float3 noise = tex2Dlod(_MotuWindNoise, float4(uv, 0.0, 0.0)).rgb;
    float crossedNoise = tex2Dlod(_MotuWindNoise, float4(crossedUv, 0.0, 0.0)).b;
    float2 broadWarp = float2(noise.b, crossedNoise) * 2.0 - 1.0;
    return (broadWarp * 0.9 + (noise.rg - 0.5) * 0.15)
        * max(_WaveDomainWarp, 0.0);
}

float MotuOceanAddSquallChop(float2 worldPosition, float pixelFootprint,
    inout float unresolvedVariance, inout float3 displacement,
    inout float2 heightDerivative, inout float crestCurvature)
{
    float multiplier = MotuSquallWindMultiplier(worldPosition);
    if (multiplier <= 1.00001) return 0.0;
    float activity = 1.0 - rcp(multiplier);
    float amplitude = MotuOceanDirectionalEnvelope() * (.20 / 1.22) * activity;
    float2 wind = MotuWindDirection();
    float2 drift = MOTU_OCEAN_SAMPLE_WIND_POSITION(worldPosition) - worldPosition;
    float3 chop = 0.0;
    float2 derivative = 0.0;
    float maximumHeight = 0.0;
    // Short, crest-biased wind waves supply real geometry beneath the moving
    // footprint. The shared sampler also advances their integrated wind phase.
    [unroll] for (int band = 0; band < 3; band++)
    {
        float2 direction = band == 0 ? wind : band == 1
            ? float2(wind.x * .8660254 - wind.y * .5, wind.x * .5 + wind.y * .8660254)
            : float2(wind.x * .9396926 + wind.y * .3420201, -wind.x * .3420201 + wind.y * .9396926);
        float wavelength = band == 0 ? 18.0 : band == 1 ? 10.0 : 6.0;
        float weight = band == 0 ? .5 : band == 1 ? .3 : .2;
        float phase = dot(direction, drift) * (6.28318530718 / wavelength) * .35;
        float height; float2 envelope;
        MotuAccumulateOceanWave(float4(direction, wavelength, phase), amplitude * weight, 1.0,
            1.0, 1.0, worldPosition, pixelFootprint, unresolvedVariance,
            chop, derivative, crestCurvature, height, envelope);
        maximumHeight += max(envelope.y, 0.0);
    }
    derivative += chop.y * MotuSquallWindMultiplierGradient(worldPosition)
        / max(activity * multiplier * multiplier, .00001);
    displacement += chop;
    heightDerivative += derivative;
    return maximumHeight;
}

void MotuEvaluateOceanWaveField(
    float2 worldPosition,
    float pixelFootprint,
    out float unresolvedVariance,
    out float3 displacement,
    out float2 heightDerivative,
    out float crestCurvature,
    out float maximumHeight)
{
    unresolvedVariance = 0.0;
    crestCurvature = 0.0;
    displacement = 0.0;
    heightDerivative = 0.0;
    float4 maximumHeights = 0.0;
    float2 windAdvectedPosition = MOTU_OCEAN_SAMPLE_WIND_POSITION(worldPosition);
    float2 domainWarp = MotuOceanDomainWarp(windAdvectedPosition);
    float longestWavelength = max(
        max(max(_OceanWave0.z, _OceanWave1.z),
            max(_OceanWave2.z, _OceanWave3.z)),
        0.25);
    float4 amplitudeScales = float4(
        MotuOceanWaveAmplitudeScale(
            windAdvectedPosition, _OceanWave0.z, longestWavelength,
            float2(0.0, 0.0)),
        MotuOceanWaveAmplitudeScale(
            windAdvectedPosition, _OceanWave1.z, longestWavelength,
            float2(0.173, 0.419)),
        MotuOceanWaveAmplitudeScale(
            windAdvectedPosition, _OceanWave2.z, longestWavelength,
            float2(0.371, 0.619)),
        MotuOceanWaveAmplitudeScale(
            windAdvectedPosition, _OceanWave3.z, longestWavelength,
            float2(0.733, 0.281)));

    MotuAccumulateOceanWaveTransition(
        MOTU_OCEAN_SAMPLE_PATTERN(_OceanWaveFrom0, _OceanWaveSpeeds.x),
        MOTU_OCEAN_SAMPLE_PATTERN(_OceanWaveTo0, _OceanWaveSpeeds.x),
        _OceanWave0.w,
        _OceanWaveChoppiness.x,
        amplitudeScales.x,
        worldPosition + domainWarp,
        pixelFootprint, unresolvedVariance,
        displacement,
        heightDerivative,
        crestCurvature, maximumHeights.x);
    MotuAccumulateOceanWaveTransition(
        MOTU_OCEAN_SAMPLE_PATTERN(_OceanWaveFrom1, _OceanWaveSpeeds.y),
        MOTU_OCEAN_SAMPLE_PATTERN(_OceanWaveTo1, _OceanWaveSpeeds.y),
        _OceanWave1.w,
        _OceanWaveChoppiness.y,
        amplitudeScales.y,
        worldPosition + float2(-domainWarp.y, domainWarp.x) * 0.82,
        pixelFootprint, unresolvedVariance,
        displacement,
        heightDerivative,
        crestCurvature, maximumHeights.y);
    MotuAccumulateOceanWaveTransition(
        MOTU_OCEAN_SAMPLE_PATTERN(_OceanWaveFrom2, _OceanWaveSpeeds.z),
        MOTU_OCEAN_SAMPLE_PATTERN(_OceanWaveTo2, _OceanWaveSpeeds.z),
        _OceanWave2.w,
        _OceanWaveChoppiness.z,
        amplitudeScales.z,
        worldPosition - domainWarp * 0.61,
        pixelFootprint, unresolvedVariance,
        displacement,
        heightDerivative,
        crestCurvature, maximumHeights.z);
    MotuAccumulateOceanWaveTransition(
        MOTU_OCEAN_SAMPLE_PATTERN(_OceanWaveFrom3, _OceanWaveSpeeds.w),
        MOTU_OCEAN_SAMPLE_PATTERN(_OceanWaveTo3, _OceanWaveSpeeds.w),
        _OceanWave3.w,
        _OceanWaveChoppiness.w,
        amplitudeScales.w,
        worldPosition + float2(domainWarp.y, -domainWarp.x) * 1.13,
        pixelFootprint, unresolvedVariance,
        displacement,
        heightDerivative,
        crestCurvature, maximumHeights.w);

    float chopHeight = MotuOceanAddSquallChop(worldPosition, pixelFootprint,
        unresolvedVariance, displacement, heightDerivative, crestCurvature);
    float squallGain = MotuOceanApplySquall(worldPosition, displacement, heightDerivative, crestCurvature);
    MotuOceanApplyIslandShelter(worldPosition,
        displacement, heightDerivative, crestCurvature);
    float shelterScale = MotuOceanShelterWaveScale(worldPosition);
    unresolvedVariance *= shelterScale * shelterScale * squallGain * squallGain;
    maximumHeight = (dot(maximumHeights, float4(1, 1, 1, 1)) + chopHeight) * shelterScale * squallGain;
}

void MotuEvaluateOceanWaveField(float2 worldPosition, float pixelFootprint,
    out float unresolvedVariance, out float3 displacement,
    out float2 heightDerivative, out float crestCurvature)
{
    float unusedMaximumHeight;
    MotuEvaluateOceanWaveField(worldPosition, pixelFootprint, unresolvedVariance,
        displacement, heightDerivative, crestCurvature, unusedMaximumHeight);
}

void MotuEvaluateOceanWaveField(float2 worldPosition,
    out float3 displacement, out float2 heightDerivative, out float crestCurvature)
{
    float unusedVariance;
    MotuEvaluateOceanWaveField(worldPosition, 0, unusedVariance,
        displacement, heightDerivative, crestCurvature);
}

void MotuEvaluateOceanWaveField(float2 worldPosition, out float3 displacement,
    out float2 heightDerivative)
{
    float unusedCurvature;
    MotuEvaluateOceanWaveField(worldPosition, displacement, heightDerivative, unusedCurvature);
}

void MotuEvaluateOnshoreWaveField(
    float2 worldPosition,
    out float3 displacement,
    out float2 heightDerivative,
    out float influence,
    out float breakerFoam,
    out float crestCurvature)
{
    displacement = 0.0;
    heightDerivative = 0.0;
    influence = 0.0;
    breakerFoam = 0.0;
    crestCurvature = 0.0;
    [branch]
    if (_OnshoreWaveEnabled <= 0.0001 || _OnshoreWaveParameters.y <= 0.0)
    {
        return;
    }

    float2 onshoreDirection;
    float coastalCoordinate;
    MotuOceanOnshoreField(
        worldPosition,
        onshoreDirection,
        influence,
        coastalCoordinate);
    float waterDepth = saturate(MotuOceanCoastalData(worldPosition).b) * MotuSeaMaskDepthMetres;
    float2 wallUv = (worldPosition - _WaveAttenuationWorldRect.xy) * _WaveAttenuationWorldRect.zw;
    float wallDistance = tex2Dlod(_WaveWallDistanceTex, float4(saturate(wallUv), 0.0, 0.0)).r
        * MotuSeaMaskLandDistanceMetres;
    // Give the exterior wall the same breaker shape as a steep shore. Use
    // actual seabed depth for displacement limits and other ocean queries.
    float breakerDepth = waterDepth;
    if (wallDistance > 0.0 && wallDistance < 18.0
        && wallDistance <= coastalCoordinate * MotuSeaMaskLandDistanceMetres + 0.55)
        breakerDepth = min(waterDepth, wallDistance * 0.38);
    influence *= 1.0 - smoothstep(MotuOceanAttenuationDepthMetres,
        MotuSeaMaskDepthMetres, breakerDepth);
    [branch]
    if (influence <= 0.0001)
    {
        return;
    }
    MotuAccumulateOnshoreWave(
        onshoreDirection,
        influence,
        coastalCoordinate,
        breakerDepth,
        displacement,
        heightDerivative,
        breakerFoam,
        crestCurvature);
    MotuOceanApplySquall(worldPosition, displacement, heightDerivative, crestCurvature);
    MotuOceanApplyIslandShelter(worldPosition,
        displacement, heightDerivative, crestCurvature);
    breakerFoam *= MotuOceanShelterWaveScale(worldPosition);
}

void MotuEvaluateOnshoreWaveField(float2 worldPosition, out float3 displacement,
    out float2 heightDerivative, out float influence, out float breakerFoam)
{
    float unusedCurvature;
    MotuEvaluateOnshoreWaveField(worldPosition, displacement, heightDerivative,
        influence, breakerFoam, unusedCurvature);
}

float MotuOceanOrdinaryWaveAllowance(float4 coastalData, float onshoreInfluence)
{
    // With coastal waves active, their crossfade replaces the old shore/depth
    // attenuation. Keep river suppression and the shared seabed height limit.
    // Without a coastal wave, retain the original ordinary-swell behaviour.
    float coastalEnabled = _OnshoreWaveParameters.y > 0.0 ? saturate(_OnshoreWaveEnabled) : 0.0;
    return lerp(coastalData.r, coastalData.a, coastalEnabled)
        * (1.0 - saturate(onshoreInfluence));
}

float MotuOceanGeometryFootprint(float localRadius)
{
    if (_OceanGeometryLod.w <= 0.0 || localRadius <= _OceanGeometryLod.x)
        return 0.0;
    float spacing = max(_OceanGeometryLod.y, 0.5);
    float rows = max(_OceanGeometryLod.z, 2.0);
    float distance = localRadius - _OceanGeometryLod.x;
    // Smoothly follow the 2x/4x/8x outer grid, then the 16x distant band.
    // Radial distance is conservative at square-ring corners and avoids LOD seams.
    float coarseSpacing = min(_OceanGeometryLod.w, 8.0 * spacing);
    float footprint = min(coarseSpacing, 2.0 * spacing + distance / rows);
    footprint += max(0.0, _OceanGeometryLod.w - coarseSpacing)
        * smoothstep(2.0 * _OceanGeometryLod.x,
            2.0 * _OceanGeometryLod.x + _OceanGeometryLod.w * rows, localRadius);
    return footprint * smoothstep(0.0, 2.0 * spacing * rows, distance);
}

void MotuEvaluateOceanWaveDisplacement(
    float2 worldPosition,
    float localRadius,
    out float3 displacement)
{
    displacement = 0.0;
    float distanceFade = 1.0 - smoothstep(
        _WaveFadeStart,
        max(_WaveFadeEnd, _WaveFadeStart + 0.001),
        localRadius);
    float geometryWeight = distanceFade * saturate(_GeometricWaves);
    [branch]
    if (geometryWeight <= 0.0001)
    {
        return;
    }
    float4 coastalData = MotuOceanCoastalData(worldPosition);
    float2 unusedBaseDerivative;
    float unusedVariance, unusedCurvature;
    float geometryFootprint = MotuOceanGeometryFootprint(localRadius);
    MotuEvaluateOceanWaveField(
        worldPosition, geometryFootprint, unusedVariance,
        displacement,
        unusedBaseDerivative, unusedCurvature);
    float3 onshoreDisplacement;
    float2 unusedOnshoreDerivative;
    float onshoreInfluence;
    float unusedBreakerFoamSlope;
    MotuEvaluateOnshoreWaveField(
        worldPosition,
        onshoreDisplacement,
        unusedOnshoreDerivative,
        onshoreInfluence,
        unusedBreakerFoamSlope);
    // Breaking crests include finer shape than ordinary swell; remove them
    // when the coarse grid cannot resolve even their first harmonic.
    onshoreDisplacement *= MotuOceanWaveResolution(_OnshoreWaveParameters.x * 0.5, geometryFootprint);
    displacement *= MotuOceanOrdinaryWaveAllowance(coastalData, onshoreInfluence);
    float depthWaveScale = MotuOceanDepthWaveScale(coastalData, worldPosition);
    displacement = (displacement + onshoreDisplacement)
        * geometryWeight
        * depthWaveScale;
}

float MotuOceanLargestWaveHeight()
{
    float4 amplitudes = max(float4(_OceanWave0.w, _OceanWave1.w,
        _OceanWave2.w, _OceanWave3.w), 0.0);
    float4 peaks = amplitudes * (1.0 + 0.22 * saturate(_OceanWaveChoppiness))
        * (1.0 + saturate(_WaveAmplitudeVariation));
    float largest = max(max(peaks.x, peaks.y), max(peaks.z, peaks.w));
    float shorePeak = max(_OnshoreWaveParameters.y, 0.0)
        * (1.0 + 0.22 * saturate(_OnshoreWaveParameters.w))
        * saturate(_OnshoreWaveEnabled);
    return max(largest, shorePeak) * max(_MotuWeatherWind.w, 0.0);
}

float MotuOceanLargestWaveHeight(float2 worldPosition)
{
    return (MotuOceanLargestWaveHeight() + MotuOceanSquallChopEnvelope(worldPosition)) * MotuOceanSquallGain(worldPosition);
}

float MotuOceanHeightTranslucency(float heightAboveSeaPlane)
{
    float maximumHeight = MotuOceanLargestWaveHeight();
    if (maximumHeight <= 0.0001) return 0.0;
    float height = saturate(heightAboveSeaPlane / maximumHeight);
    // Mostly proportional to actual height, with a flat tangent at sea level
    // to avoid bringing back a sharp border between lit crests and dark troughs.
    return height * smoothstep(0.0, 0.15, height);
}

float MotuOceanHeightTranslucency(float heightAboveSeaPlane, float2 worldPosition)
{
    float maximumHeight = MotuOceanLargestWaveHeight(worldPosition);
    if (maximumHeight <= 0.0001) return 0.0;
    float height = saturate(heightAboveSeaPlane / maximumHeight);
    return height * smoothstep(0.0, 0.15, height);
}

float MotuOceanSurfaceTranslucency(float renderedHeight, float analyticResponse, float localRadius)
{
    // Switch to the same analytic waves used by distant normals before mesh
    // displacement fades out. Near the viewer, retain hull-clamped heights.
    float farBlend = smoothstep(max(_WaveFadeStart, 0.0) * 0.75,
        max(_WaveFadeStart, 0.001), localRadius);
    return lerp(MotuOceanHeightTranslucency(renderedHeight), analyticResponse, farBlend);
}

float MotuOceanSurfaceTranslucency(float renderedHeight, float analyticResponse, float localRadius, float2 worldPosition)
{
    float farBlend = smoothstep(max(_WaveFadeStart, 0.0) * 0.75,
        max(_WaveFadeStart, 0.001), localRadius);
    return lerp(MotuOceanHeightTranslucency(renderedHeight, worldPosition), analyticResponse, farBlend);
}

float MotuOceanFoamAllowance(float4 coastalData, float ordinaryAllowance, float onshoreInfluence)
{
    float ordinaryAmplitude = (max(_OceanWave0.w, 0.0) + max(_OceanWave1.w, 0.0)
        + max(_OceanWave2.w, 0.0) + max(_OceanWave3.w, 0.0))
        * (1.0 + saturate(_WaveAmplitudeVariation)) * ordinaryAllowance;
    float localAmplitude = (ordinaryAmplitude + max(_OnshoreWaveParameters.y, 0.0) * onshoreInfluence)
        * max(_MotuWeatherWind.w, 0.0) * saturate(_GeometricWaves)
        * MotuOceanDepthWaveScale(coastalData);
    // Use the local wave envelope, not instantaneous height, so foam does not
    // blink as crests pass sea level. Exclude strongly flattened river channels.
    return smoothstep(0.10, 0.25, localAmplitude) * smoothstep(0.02, 0.10, coastalData.a);
}

float MotuOceanFoamAllowance(float4 coastalData, float ordinaryAllowance, float onshoreInfluence, float2 worldPosition)
{
    float ordinaryAmplitude = (max(_OceanWave0.w, 0.0) + max(_OceanWave1.w, 0.0)
        + max(_OceanWave2.w, 0.0) + max(_OceanWave3.w, 0.0))
        * (1.0 + saturate(_WaveAmplitudeVariation)) * ordinaryAllowance;
    float localAmplitude = (ordinaryAmplitude + max(_OnshoreWaveParameters.y, 0.0) * onshoreInfluence)
        * max(_MotuWeatherWind.w, 0.0) * MotuOceanSquallGain(worldPosition) * saturate(_GeometricWaves)
        * MotuOceanDepthWaveScale(coastalData, worldPosition);
    return smoothstep(0.10, 0.25, localAmplitude) * smoothstep(0.02, 0.10, coastalData.a);
}

float MotuOceanFoamHeightAllowance(float heightAboveSeaPlane)
{
    // Coastal breakers retain their existing visible-height limit. Ordinary
    // whitecaps use the combined directional wave height and its own maximum.
    return smoothstep(0.10, 0.25, heightAboveSeaPlane);
}

float MotuOceanSurfaceFoam(float freshFoam, float storedFoam,
    float localWaveAllowance, float renderedHeight)
{
    // Fresh wave foam already owns its combined analytic height mask. Avoid
    // applying another height threshold after distant geometry fades flat.
    // Stored coastal/wake foam still uses the local activity allowance.
    return max(freshFoam, storedFoam * localWaveAllowance);
}

float2 MotuFoamCellSeed(float2 cell)
{
    float3 seed = frac(float3(cell.x, cell.y, cell.x) * 0.1031);
    seed += dot(seed, seed.yzx + 33.33);
    return frac((seed.xx + seed.yz) * seed.zy);
}

float2 MotuOceanFoamUv(float2 worldPosition)
{
    float2 uv = (worldPosition - _OceanFoamTravel.xy)
        / max(_WhitecapNoiseWorldSize, 0.5);
    float strength = max(_WhitecapDistortionStrength, 0.0);
    [branch]
    if (strength <= 0.0001) return uv;

    float frequency = 4.0 * clamp(_WhitecapDistortionScale, 0.1, 1.0);
    float2 q = uv * frequency;
    float2 cell = floor(q);
    float2 local = frac(q);
    float phaseSin;
    float phaseCos;
    sincos(_OceanFoamTravel.z, phaseSin, phaseCos);
    float2 pull = 0.0;
    float weightSum = 0.0;
    // Soft cellular attraction bends the one foam texture into rounded pockets.
    // Blend nearby sites instead of switching abruptly at Voronoi boundaries.
    [unroll]
    for (int y = -1; y <= 1; y++)
    {
        [unroll]
        for (int x = -1; x <= 1; x++)
        {
            float2 offset = float2(x, y);
            float2 seed = MotuFoamCellSeed(cell + offset) * 2.0 - 1.0;
            float2 orbit = float2(seed.x * phaseCos - seed.y * phaseSin,
                seed.x * phaseSin + seed.y * phaseCos);
            float2 centre = offset + 0.5 + seed * 0.10 + orbit * 0.09;
            float2 delta = centre - local;
            float distanceSquared = dot(delta, delta);
            // Sites stay at least 0.27 cells inside their tile. A radius of
            // 1.2 therefore vanishes before any site leaves this 3x3 search.
            float support = saturate(1.0 - distanceSquared / 1.44);
            float weight = support * support * support * exp2(-6.0 * distanceSquared);
            pull += delta * weight;
            weightSum += weight;
        }
    }
    return uv + pull / max(weightSum, 0.0001) * (strength / frequency);
}

float MotuOceanFoamPatches(float2 worldPosition, float pixelFootprint)
{
    // One noise lookup for coverage: there is no second breakup/opacity layer.
    float lod = max(0, log2(max(pixelFootprint * 256.0
        / max(_WhitecapNoiseWorldSize, 0.5), 1.0)));
    float foamNoise = tex2Dlod(_MotuWindNoise,
        float4(MotuOceanFoamUv(worldPosition), 0.0, lod)).r;
    float threshold = 1.0 - saturate(_WhitecapCoverage);
    // Broaden the coverage threshold as the noise distribution is averaged,
    // rather than turning a grey mip into an almost solid white patch.
    float width = lerp(0.12, 0.4, saturate(lod * 0.25));
    return smoothstep(threshold - width, threshold + width, foamNoise);
}

float MotuOceanFoamPatches(float2 worldPosition)
{
    return MotuOceanFoamPatches(worldPosition, 0);
}

void MotuEvaluateOceanWaveNormal(
    float2 worldPosition,
    float pixelFootprint,
    out float unresolvedVariance,
    out float3 worldNormal,
    out float whitecap,
    out float crestResponse,
    out float foamAllowance,
    out float coastalWhitecap)
{
    unresolvedVariance = 0;
    worldNormal = float3(0.0, 1.0, 0.0);
    whitecap = 0.0;
    crestResponse = 0.0;
    foamAllowance = 0.0;
    coastalWhitecap = 0.0;
    float geometricWaveWeight = saturate(_GeometricWaves);
    [branch]
    if (geometricWaveWeight <= 0.0001)
    {
        return;
    }
    float4 coastalData = MotuOceanCoastalData(worldPosition);
    float3 baseDisplacement;
    float2 baseHeightDerivative;
    float baseCurvature;
    float maximumHeight;
    MotuEvaluateOceanWaveField(
        worldPosition, pixelFootprint, unresolvedVariance,
        baseDisplacement,
        baseHeightDerivative,
        baseCurvature, maximumHeight);

    float3 onshoreDisplacement;
    float2 onshoreHeightDerivative;
    float onshoreInfluence;
    float breakerFoam;
    float onshoreCurvature;
    MotuEvaluateOnshoreWaveField(
        worldPosition,
        onshoreDisplacement,
        onshoreHeightDerivative,
        onshoreInfluence,
        breakerFoam,
        onshoreCurvature);
    float onshoreResolved = MotuOceanWaveResolution(_OnshoreWaveParameters.x, pixelFootprint);
    // Use the envelope rather than the instantaneous slope: unresolved
    // coastal waves must not make the highlight roughness flicker either.
    float onshoreSlopeEnvelope = max(_OnshoreWaveParameters.y, 0.0)
        * max(_MotuWeatherWind.w, 0.0) * MotuOceanSquallGain(worldPosition) * onshoreInfluence
        * 6.28318530718 / max(_OnshoreWaveParameters.x, 1.0)
        * MotuOceanShelterWaveScale(worldPosition);
    float onshoreVariance = onshoreSlopeEnvelope * onshoreSlopeEnvelope * 0.5
        * (1.0 - onshoreResolved * onshoreResolved);
    onshoreDisplacement *= onshoreResolved;
    onshoreHeightDerivative *= onshoreResolved;
    breakerFoam *= onshoreResolved;
    float normalAttenuation = MotuOceanOrdinaryWaveAllowance(coastalData, onshoreInfluence);
    foamAllowance = MotuOceanFoamAllowance(coastalData, normalAttenuation, onshoreInfluence, worldPosition);
    foamAllowance *= lerp(1.0, smoothstep(0.15, 0.30, MotuOceanMaximumWaveHeight(worldPosition)
        * MotuOceanShelterWaveScale(worldPosition)),
        MotuOceanIslandShelter(worldPosition));
    float surfaceWaveAllowance = max(normalAttenuation, onshoreInfluence);
    [branch]
    if (surfaceWaveAllowance <= 0.0001)
    {
        unresolvedVariance = 0;
        return;
    }
    float3 combinedDisplacement = baseDisplacement * normalAttenuation
        + onshoreDisplacement;
    float depthWaveScale = MotuOceanDepthWaveScale(coastalData, worldPosition);
    combinedDisplacement *= depthWaveScale;
    unresolvedVariance = (unresolvedVariance * normalAttenuation * normalAttenuation
        + onshoreVariance) * geometricWaveWeight * geometricWaveWeight * depthWaveScale * depthWaveScale;
    float2 heightDerivative = (
        baseHeightDerivative * normalAttenuation
        + onshoreHeightDerivative)
        * geometricWaveWeight
        * depthWaveScale;
    worldNormal = normalize(float3(
        -heightDerivative.x,
        1.0,
        -heightDerivative.y));

    crestResponse = MotuOceanHeightTranslucency(combinedDisplacement.y * geometricWaveWeight, worldPosition);

    float brokenPatches = MotuOceanFoamPatches(worldPosition, pixelFootprint);
    // A single threshold against the maximum simultaneous crest of all four
    // directional waves. Storms widen the ordinary top-twenty-percent crest
    // band and strengthen deposition even once the ambient wind factor is full.
    float stormActivity = MotuOceanSquallActivity(worldPosition);
    float crestThreshold = lerp(.80, .55, stormActivity);
    float crestMask = maximumHeight > 0.000001
        ? smoothstep(maximumHeight * crestThreshold, maximumHeight, baseDisplacement.y) : 0.0;
    float windStrength = saturate(MotuWindSpeedAt(worldPosition)
        / max(_WhitecapFullWindSpeed, 0.001));
    float ordinaryWhitecap = crestMask * windStrength * lerp(1.0, 2.5, stormActivity)
        * normalAttenuation * geometricWaveWeight * brokenPatches;
    float breakerWhitecap = breakerFoam * geometricWaveWeight * brokenPatches;
    float masterWeight = max(_WhitecapStrength, 0.0) * foamAllowance;
    coastalWhitecap = breakerWhitecap * masterWeight
        * MotuOceanFoamHeightAllowance(combinedDisplacement.y * geometricWaveWeight);
    whitecap = max(ordinaryWhitecap * masterWeight, coastalWhitecap);
}

void MotuEvaluateOceanWaveNormal(float2 worldPosition, float pixelFootprint,
    out float unresolvedVariance, out float3 worldNormal, out float whitecap,
    out float crestResponse, out float foamAllowance)
{
    float unusedCoastalWhitecap;
    MotuEvaluateOceanWaveNormal(worldPosition, pixelFootprint, unresolvedVariance,
        worldNormal, whitecap, crestResponse, foamAllowance, unusedCoastalWhitecap);
}

void MotuEvaluateOceanWaveNormal(float2 worldPosition,
    out float3 worldNormal, out float whitecap, out float crestResponse, out float foamAllowance)
{
    float unusedVariance;
    MotuEvaluateOceanWaveNormal(worldPosition, 0, unusedVariance,
        worldNormal, whitecap, crestResponse, foamAllowance);
}

void MotuEvaluateOceanWaveNormal(float2 worldPosition, out float3 worldNormal,
    out float whitecap, out float crestResponse)
{
    float unusedFoamAllowance;
    MotuEvaluateOceanWaveNormal(worldPosition, worldNormal, whitecap, crestResponse, unusedFoamAllowance);
}

void MotuEvaluateOceanWaveNormal(float2 worldPosition, out float3 worldNormal,
    out float whitecap)
{
    float unusedResponse;
    MotuEvaluateOceanWaveNormal(worldPosition, worldNormal, whitecap, unusedResponse);
}

#endif
