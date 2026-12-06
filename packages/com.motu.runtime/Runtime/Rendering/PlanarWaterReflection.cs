using System.Collections.Generic;
using Motu.Streaming;
using UnityEngine;
using UnityEngine.Rendering;
using UnityEngine.Rendering.Universal;

namespace Motu.Rendering
{
    [DisallowMultipleComponent]
    [RequireComponent(typeof(Camera))]
    [UnityEngine.Scripting.APIUpdating.MovedFrom(true, sourceNamespace: "", sourceAssembly: "Assembly-CSharp", sourceClassName: "PlanarWaterReflection")]
    public sealed class PlanarWaterReflection : MonoBehaviour
    {
        internal const string TextureName = "_PlanarReflectionTexture";
        internal const string MatrixName = "_PlanarReflectionMatrix";
        internal const string AvailableName = "_PlanarReflectionAvailable";
        public const string ViewerPositionName = "_PlanarReflectionViewerPosition";
        internal const string FogSettingsName = "_MotuReflectionFogSettings";
        internal const string FogColorName = "_MotuReflectionFogColor";
        public const string SimplifiedShaderName = "Motu/Planar Reflection Simplified";
        public const string ReplacementTag = "MotuReflection";

        private static readonly int ReflectionTextureId = Shader.PropertyToID(TextureName);
        private static readonly int ReflectionMatrixId = Shader.PropertyToID(MatrixName);
        private static readonly int ReflectionAvailableId = Shader.PropertyToID(AvailableName);
        internal static readonly int ReflectionLakeId = Shader.PropertyToID("_PlanarReflectionLake");
        internal static readonly int ReflectionPlaneId = Shader.PropertyToID("_PlanarReflectionPlane");
        private static readonly int ReflectionMaxMipId = Shader.PropertyToID("_PlanarReflectionMaxMip");
        private static readonly int ReflectionViewerPositionId = Shader.PropertyToID(
            ViewerPositionName);
        private static readonly int ReflectionFogSettingsId = Shader.PropertyToID(FogSettingsName);
        private static readonly int ReflectionFogColorId = Shader.PropertyToID(FogColorName);
        private static readonly HashSet<Camera> ReflectionCameras = new HashSet<Camera>();

        [Tooltip("Transform whose local XZ plane defines sea level.")]
        [SerializeField] private Transform reflectionPlane;

        [Tooltip("Fraction of the viewer resolution used by the reflection camera.")]
        [Range(0.25f, 1f)]
        [SerializeField] private float resolutionScale = 0.5f;

        [Tooltip("Small offset that prevents geometry on the water plane from leaking into the reflection.")]
        [Min(0f)]
        [SerializeField] private float clipPlaneOffset = 0.07f;

        [Tooltip("Layers visible in reflections. The Water layer is always excluded.")]
        [SerializeField] private LayerMask reflectionLayers = ~0;

        [Tooltip("Render broad material colours with one inexpensive pass per object instead of replaying detailed terrain, bark, grass, and foliage shaders.")]
        [SerializeField] private bool useSimplifiedShader = true;

        [SerializeField] private Shader simplifiedReflectionShader;

        [Tooltip("Render the reflection once every N viewer-camera frames and reuse it between updates.")]
        [Range(1, 4)]
        [SerializeField] private int frameInterval = 2;

        private Camera sourceCamera;
        private Camera reflectionCamera;
        private int firstPersonHiddenMask;
        private RenderTexture reflectionTexture;
        private bool reflectionTextureUsesHdr;
        private bool lastRenderUsedSimplifiedShader;
        private bool hasRenderedReflection;
        private int framesUntilRender;
        private int reflectionRenderCount;
        private readonly Plane[] viewFrustum = new Plane[6];
        private Plane renderedPlane;
        private bool renderedLake;
        private Matrix4x4 renderedMatrix;

        public Transform ReflectionPlane => reflectionPlane;
        public Camera ReflectionCamera => reflectionCamera;
        public bool UseSimplifiedShader => useSimplifiedShader;
        public Shader SimplifiedReflectionShader => simplifiedReflectionShader;
        public bool LastRenderUsedSimplifiedShader => lastRenderUsedSimplifiedShader;
        public int FrameInterval => frameInterval;
        public int ReflectionRenderCount => reflectionRenderCount;

        public static bool IsReflectionCamera(Camera camera)
        {
            return camera != null && ReflectionCameras.Contains(camera);
        }

        public void Configure(Transform plane)
        {
            reflectionPlane = plane;
            ResolveSimplifiedShader();
        }

        private void OnEnable()
        {
            sourceCamera = GetComponent<Camera>();
            firstPersonHiddenMask = LayerMask.GetMask("First Person Hidden");
            RenderPipelineManager.beginCameraRendering += BeginCameraRendering;
            EnsureSourceDepthTexture();
            ResolveSimplifiedShader();
            Shader.SetGlobalFloat(ReflectionAvailableId, 0f);
        }

        private void OnDisable()
        {
            RenderPipelineManager.beginCameraRendering -= BeginCameraRendering;
            ReleaseResources();
        }

        private void OnDestroy()
        {
            ReleaseResources();
        }

        private void OnValidate()
        {
            resolutionScale = Mathf.Clamp(resolutionScale, 0.25f, 1f);
            clipPlaneOffset = Mathf.Max(clipPlaneOffset, 0f);
            frameInterval = Mathf.Clamp(frameInterval, 1, 4);
        }

        private void BeginCameraRendering(ScriptableRenderContext context, Camera camera)
        {
            if (camera == sourceCamera) PrepareReflection();
        }

        internal void PrepareReflection()
        {
            if (!enabled || reflectionPlane == null)
            {
                Shader.SetGlobalFloat(ReflectionAvailableId, 0f);
                return;
            }

            if (sourceCamera == null)
            {
                sourceCamera = GetComponent<Camera>();
            }
            if (sourceCamera == null || sourceCamera.pixelWidth <= 0 || sourceCamera.pixelHeight <= 0)
            {
                Shader.SetGlobalFloat(ReflectionAvailableId, 0f);
                return;
            }
            EnsureSourceDepthTexture();

            var seaPlane = new Plane(reflectionPlane.up, reflectionPlane.position);
            var seaRenderer = reflectionPlane.GetComponent<Renderer>();
            var seaVisible = reflectionPlane.gameObject.activeInHierarchy
                && (seaRenderer == null || seaRenderer.enabled
                    && (sourceCamera.cullingMask & (1 << seaRenderer.gameObject.layer)) != 0);
            var useLake = TerrainTileStreamer.TrySelectReflectionLake(sourceCamera, seaPlane,
                seaVisible, hasRenderedReflection && renderedLake ? renderedPlane : null,
                viewFrustum, out var lakePlane);
            if (!useLake && !seaVisible)
            {
                hasRenderedReflection = false;
                Shader.SetGlobalFloat(ReflectionAvailableId, 0f);
                return;
            }
            var plane = useLake ? lakePlane : seaPlane;
            EnsureReflectionCamera();
            EnsureReflectionTexture();
            if (hasRenderedReflection && framesUntilRender > 0 && useLake == renderedLake
                && TerrainTileStreamer.ReflectionPlanesMatch(plane, renderedPlane))
            {
                framesUntilRender--;
                PublishReflection();
                return;
            }
            RenderReflection(plane);
            renderedPlane = plane;
            renderedLake = useLake;
            hasRenderedReflection = true;
            framesUntilRender = Mathf.Max(frameInterval - 1, 0);
            PublishReflection();
        }

        private void EnsureReflectionCamera()
        {
            if (reflectionCamera != null)
            {
                return;
            }

            var reflectionObject = new GameObject("Planar Water Reflection Camera")
            {
                hideFlags = HideFlags.HideAndDontSave,
            };
            reflectionCamera = reflectionObject.AddComponent<Camera>();
            reflectionCamera.enabled = false;
            ReflectionCameras.Add(reflectionCamera);
        }

        private void EnsureSourceDepthTexture()
        {
            if (sourceCamera != null)
            {
                sourceCamera.depthTextureMode |= DepthTextureMode.Depth;
            }
        }

        private void EnsureReflectionTexture()
        {
            var width = Mathf.Max(64, Mathf.RoundToInt(sourceCamera.pixelWidth * resolutionScale));
            var height = Mathf.Max(64, Mathf.RoundToInt(sourceCamera.pixelHeight * resolutionScale));
            var format = sourceCamera.allowHDR
                ? RenderTextureFormat.DefaultHDR
                : RenderTextureFormat.Default;
            if (reflectionTexture != null
                && reflectionTexture.width == width
                && reflectionTexture.height == height
                && reflectionTextureUsesHdr == sourceCamera.allowHDR)
            {
                return;
            }

            ReleaseReflectionTexture();
            reflectionTexture = new RenderTexture(width, height, 24, format)
            {
                name = "Planar Water Reflection",
                hideFlags = HideFlags.DontSave,
                filterMode = FilterMode.Trilinear,
                wrapMode = TextureWrapMode.Clamp,
                antiAliasing = 1,
                useMipMap = true,
                autoGenerateMips = false,
            };
            reflectionTextureUsesHdr = sourceCamera.allowHDR;
            reflectionTexture.Create();
            hasRenderedReflection = false;
            framesUntilRender = 0;
        }

        private void RenderReflection(Plane surface)
        {
            reflectionCamera.CopyFrom(sourceCamera);
            reflectionCamera.enabled = false;
            reflectionCamera.targetTexture = reflectionTexture;
            reflectionCamera.depthTextureMode = DepthTextureMode.None;
            reflectionCamera.allowMSAA = false;
            reflectionCamera.allowDynamicResolution = false;

            var waterLayer = LayerMask.NameToLayer("Water");
            var waterMask = waterLayer >= 0 ? 1 << waterLayer : 0;
            // The viewer may hide their own head and hat while both still belong in the water.
            reflectionCamera.cullingMask = (sourceCamera.cullingMask | firstPersonHiddenMask)
                & reflectionLayers.value
                & ~waterMask;

            var planeNormal = surface.normal;
            var planePosition = -surface.distance * planeNormal;
            var plane = new Vector4(
                planeNormal.x,
                planeNormal.y,
                planeNormal.z,
                surface.distance);
            var reflectionMatrix = CalculateReflectionMatrix(plane);

            var reflectedPosition = reflectionMatrix.MultiplyPoint(sourceCamera.transform.position);
            var reflectedForward = reflectionMatrix.MultiplyVector(sourceCamera.transform.forward);
            var reflectedUp = reflectionMatrix.MultiplyVector(sourceCamera.transform.up);
            reflectionCamera.transform.SetPositionAndRotation(
                reflectedPosition,
                Quaternion.LookRotation(reflectedForward, reflectedUp));
            reflectionCamera.worldToCameraMatrix = sourceCamera.worldToCameraMatrix * reflectionMatrix;

            var clipPlane = CameraSpacePlane(
                reflectionCamera,
                planePosition,
                planeNormal,
                1f);
            reflectionCamera.projectionMatrix = sourceCamera.CalculateObliqueMatrix(clipPlane);

            // Unity's built-in fog coordinate is derived from clip-space depth.
            // The oblique projection used to clip reflections at the water plane
            // warps that depth, so the replacement shader measures haze from the
            // real viewer position instead.
            Shader.SetGlobalVector(
                ReflectionViewerPositionId,
                sourceCamera.transform.position);
            // Supply scene fog to the reflection renderer's depth-based pass
            // so its haze is measured from the real viewer, not the mirrored eye.
            var fogMode = !RenderSettings.fog ? 0f : RenderSettings.fogMode switch
            {
                FogMode.ExponentialSquared => 1f,
                FogMode.Exponential => 2f,
                FogMode.Linear => 3f,
                _ => 0f,
            };
            Shader.SetGlobalVector(ReflectionFogSettingsId, new Vector4(
                RenderSettings.fogDensity, RenderSettings.fogStartDistance,
                RenderSettings.fogEndDistance, fogMode));
            // Global colours are uploaded verbatim, unlike material Color properties.
            // Blend reflection fog in the same colour space as the render texture.
            var fogColour = RenderSettings.fogColor;
            Shader.SetGlobalColor(ReflectionFogColorId,
                QualitySettings.activeColorSpace == ColorSpace.Linear ? fogColour.linear : fogColour);

            var previousInvertCulling = GL.invertCulling;
            try
            {
                GL.invertCulling = !previousInvertCulling;
                var replacementShader = useSimplifiedShader
                    ? ResolveSimplifiedShader()
                    : null;
                lastRenderUsedSimplifiedShader = replacementShader != null
                    && replacementShader.isSupported;
                var cameraData = reflectionCamera.GetUniversalAdditionalCameraData();
                cameraData.renderShadows = false;
                cameraData.requiresColorOption = CameraOverrideOption.Off;
                cameraData.requiresDepthOption = RenderSettings.fog
                    ? CameraOverrideOption.On : CameraOverrideOption.Off;
                cameraData.SetRenderer(lastRenderUsedSimplifiedShader ? 1 : 0);
                RenderPipeline.SubmitRenderRequest(reflectionCamera,
                    new UniversalRenderPipeline.SingleCameraRequest { destination = reflectionTexture });
            }
            finally
            {
                GL.invertCulling = previousInvertCulling;
            }

            reflectionTexture.GenerateMips();
            var gpuProjection = GL.GetGPUProjectionMatrix(
                reflectionCamera.projectionMatrix,
                true);
            var textureScaleAndOffset = Matrix4x4.identity;
            textureScaleAndOffset.m00 = 0.5f;
            // Render textures run opposite to reflected camera clip-space on the
            // vertical axis. Flip V so the captured scene reads as a mirror image
            // receding away from the waterline instead of an upright duplicate.
            textureScaleAndOffset.m11 = -0.5f;
            textureScaleAndOffset.m22 = 0.5f;
            textureScaleAndOffset.m03 = 0.5f;
            textureScaleAndOffset.m13 = 0.5f;
            textureScaleAndOffset.m23 = 0.5f;
            renderedMatrix = textureScaleAndOffset * gpuProjection * reflectionCamera.worldToCameraMatrix;
            reflectionRenderCount++;
        }

        private void PublishReflection()
        {
            // Cached passes still need to publish this view's texture and
            // plane when another viewer camera has rendered in between.
            var normal = renderedPlane.normal;
            Shader.SetGlobalTexture(ReflectionTextureId, reflectionTexture);
            Shader.SetGlobalMatrix(ReflectionMatrixId, renderedMatrix);
            Shader.SetGlobalFloat(ReflectionMaxMipId, reflectionTexture.mipmapCount - 1);
            Shader.SetGlobalVector(ReflectionPlaneId,
                new Vector4(normal.x, normal.y, normal.z, renderedPlane.distance));
            Shader.SetGlobalFloat(ReflectionLakeId, renderedLake ? 1f : 0f);
            Shader.SetGlobalFloat(ReflectionAvailableId, 1f);
        }

        private Vector4 CameraSpacePlane(
            Camera camera,
            Vector3 position,
            Vector3 normal,
            float sideSign)
        {
            var offsetPosition = position + normal * clipPlaneOffset;
            var worldToCamera = camera.worldToCameraMatrix;
            var cameraPosition = worldToCamera.MultiplyPoint(offsetPosition);
            var cameraNormal = worldToCamera.MultiplyVector(normal).normalized * sideSign;
            // An oblique near plane must leave the camera on its rejected side.
            // While the viewer submerges, the mirrored eye reaches this plane
            // (at -clipPlaneOffset) and then crosses it. A plane through the eye
            // makes the projection singular and camera culling reports invalid
            // frustum corners. Keep at least 1 cm between the eye and clip plane;
            // the normal above-water reflection and its waterline stay unchanged.
            var cameraDistance = Mathf.Min(
                -Vector3.Dot(cameraPosition, cameraNormal),
                -0.01f);
            return new Vector4(
                cameraNormal.x,
                cameraNormal.y,
                cameraNormal.z,
                cameraDistance);
        }

        internal static Matrix4x4 CalculateReflectionMatrix(Vector4 plane)
        {
            var matrix = Matrix4x4.identity;
            matrix.m00 = 1f - 2f * plane.x * plane.x;
            matrix.m01 = -2f * plane.x * plane.y;
            matrix.m02 = -2f * plane.x * plane.z;
            matrix.m03 = -2f * plane.w * plane.x;
            matrix.m10 = -2f * plane.y * plane.x;
            matrix.m11 = 1f - 2f * plane.y * plane.y;
            matrix.m12 = -2f * plane.y * plane.z;
            matrix.m13 = -2f * plane.w * plane.y;
            matrix.m20 = -2f * plane.z * plane.x;
            matrix.m21 = -2f * plane.z * plane.y;
            matrix.m22 = 1f - 2f * plane.z * plane.z;
            matrix.m23 = -2f * plane.w * plane.z;
            return matrix;
        }

        private void ReleaseResources()
        {
            Shader.SetGlobalFloat(ReflectionAvailableId, 0f);
            Shader.SetGlobalFloat(ReflectionMaxMipId, 0);
            Shader.SetGlobalFloat(ReflectionLakeId, 0);
            lastRenderUsedSimplifiedShader = false;
            hasRenderedReflection = false;
            framesUntilRender = 0;
            ReleaseReflectionTexture();
            if (reflectionCamera != null)
            {
                ReflectionCameras.Remove(reflectionCamera);
                DestroyUnityObject(reflectionCamera.gameObject);
                reflectionCamera = null;
            }
        }

        private void ReleaseReflectionTexture()
        {
            if (reflectionTexture == null)
            {
                return;
            }
            reflectionTexture.Release();
            DestroyUnityObject(reflectionTexture);
            reflectionTexture = null;
            reflectionTextureUsesHdr = false;
            hasRenderedReflection = false;
        }

        private static void DestroyUnityObject(Object value)
        {
            if (value == null)
            {
                return;
            }
            if (Application.isPlaying)
            {
                Destroy(value);
            }
            else
            {
                DestroyImmediate(value);
            }
        }

        private Shader ResolveSimplifiedShader()
        {
            if (simplifiedReflectionShader == null)
            {
                simplifiedReflectionShader = Motu.Rendering.MotuShaders.Find(SimplifiedShaderName);
            }
            return simplifiedReflectionShader;
        }
    }
}
