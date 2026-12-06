using System;
using UnityEngine;
using Motu.Interop;
using Motu.Streaming;
using Motu.Towns;

namespace Motu.Islands
{
    internal sealed class IslandPreparedMesh
    {
        internal readonly Vector3[] vertices;
        internal readonly Vector3[] normals;
        internal readonly int[] triangles;
        internal readonly Vector2[] uv;
        internal readonly Color[] material;
        internal readonly Vector2[] environment;
        internal readonly Vector2[] caveAttributes;
        internal readonly float[] roadCoverage;
        internal readonly float[] gravelCoverage;
        internal readonly float[] soilDeficit;
        // Derived from these exact terrain triangles during terrain preparation.
        internal WheatTileData wheat;

        internal IslandPreparedMesh(
            Vector3[] vertices,
            Vector3[] normals,
            int[] triangles,
            Vector2[] uv,
            Color[] material,
            Vector2[] environment,
            Vector2[] caveAttributes = null,
            float[] roadCoverage = null,
            float[] gravelCoverage = null,
            float[] soilDeficit = null)
        {
            this.vertices = vertices;
            this.normals = normals;
            this.triangles = triangles;
            this.uv = uv;
            this.material = material;
            this.environment = environment;
            this.caveAttributes = caveAttributes ?? Array.Empty<Vector2>();
            this.roadCoverage = roadCoverage ?? Array.Empty<float>();
            this.gravelCoverage = gravelCoverage ?? Array.Empty<float>();
            this.soilDeficit = soilDeficit ?? Array.Empty<float>();
        }
    }

    internal readonly struct IslandPreparedWaterfallFoot
    {
        internal readonly Vector3 position;
        internal readonly Vector3 direction;
        internal readonly float halfWidth;
        internal readonly float drop;

        internal IslandPreparedWaterfallFoot(
            Vector3 position,
            Vector3 direction,
            float halfWidth,
            float drop)
        {
            this.position = position;
            this.direction = direction;
            this.halfWidth = halfWidth;
            this.drop = drop;
        }
    }

    internal readonly struct IslandPreparedBoulderCollider
    {
        internal readonly Vector3 centre;
        internal readonly float radius;
        internal IslandPreparedBoulderCollider(Vector3 centre, float radius)
        {
            this.centre = centre;
            this.radius = radius;
        }
    }

    internal readonly struct IslandPreparedTreeCollider
    {
        internal readonly Vector3 bottom;
        internal readonly Vector3 top;
        internal readonly float radius;

        internal IslandPreparedTreeCollider(Vector3 bottom, Vector3 top, float radius)
        {
            this.bottom = bottom;
            this.top = top;
            this.radius = radius;
        }
    }

    internal sealed class IslandPreparedSurfaceMaps
    {
        internal readonly int width;
        internal readonly int height;
        internal int dimension => width;
        internal readonly byte[] normalRgb;
        internal readonly byte[] occlusion;

        internal IslandPreparedSurfaceMaps(int dimension, byte[] normalRgb, byte[] occlusion)
            : this(dimension, dimension, normalRgb, occlusion) { }

        internal IslandPreparedSurfaceMaps(int width, int height, byte[] normalRgb, byte[] occlusion)
        {
            if (width <= 0 || height <= 0 || width > 8192 || height > 8192)
                throw new ArgumentOutOfRangeException(nameof(width), "Invalid terrain map dimensions.");
            var pixels = checked(width * height);
            if (normalRgb == null || normalRgb.Length != checked(pixels * 3)
                || occlusion == null || occlusion.Length != pixels)
                throw new ArgumentException("Terrain map pixels do not match their dimensions.");
            this.width = width;
            this.height = height;
            this.normalRgb = normalRgb;
            this.occlusion = occlusion;
        }
    }

    internal sealed class IslandPreparedSeaMask
    {
        internal readonly int dimension;
        internal readonly byte[] rgba;

        internal IslandPreparedSeaMask(int dimension, byte[] rgba)
        {
            this.dimension = dimension;
            this.rgba = rgba;
        }
    }

    public readonly struct IslandMaterialColours
    {
        internal readonly Color dirt;
        internal readonly Color stone;
        internal readonly Color sand;

        public Color Dirt => dirt;
        public Color Stone => stone;
        public Color Sand => sand;

        public IslandMaterialColours(Color dirt, Color stone, Color sand)
        {
            this.dirt = new Color(dirt.r, dirt.g, dirt.b, 1f);
            this.stone = new Color(stone.r, stone.g, stone.b, 1f);
            this.sand = new Color(sand.r, sand.g, sand.b, 1f);
        }

        internal MotuNative.MaterialInputs ToNative()
        {
            // Unity's authored material colours are display-space values in this
            // Gamma colour-space project. The procedural texture library accepts
            // linear RGB and performs the sRGB encoding when it produces albedo
            // bytes, so decode exactly once at the engine/library boundary. This
            // keeps the baked texture colour equal to the shader fallback colour.
            var linearDirt = dirt.linear;
            var linearStone = stone.linear;
            var linearSand = sand.linear;
            return new MotuNative.MaterialInputs
            {
                dirtRed = linearDirt.r,
                dirtGreen = linearDirt.g,
                dirtBlue = linearDirt.b,
                stoneRed = linearStone.r,
                stoneGreen = linearStone.g,
                stoneBlue = linearStone.b,
                sandRed = linearSand.r,
                sandGreen = linearSand.g,
                sandBlue = linearSand.b,
            };
        }
    }

    internal sealed class IslandPreparedMaterialTexture
    {
        internal readonly int width;
        internal readonly int height;
        internal readonly float physicalTileWidthMetres;
        internal readonly float physicalTileHeightMetres;
        internal readonly float minimumHeight;
        internal readonly float maximumHeight;
        internal readonly float baseHeight;
        internal readonly byte[] albedoRgb;
        internal readonly byte[] normalRgb;
        internal readonly byte[] heightR16;
        internal readonly byte[] occlusion;

        internal IslandPreparedMaterialTexture(
            int width,
            int height,
            float physicalTileWidthMetres,
            float physicalTileHeightMetres,
            float minimumHeight,
            float maximumHeight,
            float baseHeight,
            byte[] albedoRgb,
            byte[] normalRgb,
            byte[] heightR16,
            byte[] occlusion)
        {
            var pixels = checked(width * height);
            if (width <= 0
                || height <= 0
                || !float.IsFinite(physicalTileWidthMetres)
                || physicalTileWidthMetres <= 0f
                || !float.IsFinite(physicalTileHeightMetres)
                || physicalTileHeightMetres <= 0f
                || float.IsNaN(minimumHeight)
                || float.IsInfinity(minimumHeight)
                || float.IsNaN(maximumHeight)
                || float.IsInfinity(maximumHeight)
                || float.IsNaN(baseHeight)
                || float.IsInfinity(baseHeight)
                || maximumHeight <= minimumHeight
                || baseHeight < minimumHeight
                || baseHeight > maximumHeight
                || albedoRgb == null
                || albedoRgb.Length != checked(pixels * 3)
                || normalRgb == null
                || normalRgb.Length != checked(pixels * 3)
                || heightR16 == null
                || heightR16.Length != checked(pixels * 2)
                || occlusion == null
                || occlusion.Length != pixels)
            {
                throw new InvalidOperationException(
                    "The native procedural material texture data is invalid.");
            }
            this.width = width;
            this.height = height;
            this.physicalTileWidthMetres = physicalTileWidthMetres;
            this.physicalTileHeightMetres = physicalTileHeightMetres;
            this.minimumHeight = minimumHeight;
            this.maximumHeight = maximumHeight;
            this.baseHeight = baseHeight;
            this.albedoRgb = albedoRgb;
            this.normalRgb = normalRgb;
            this.heightR16 = heightR16;
            this.occlusion = occlusion;
        }

        internal float NormalizedBaseHeight =>
            Mathf.Clamp01((baseHeight - minimumHeight) / (maximumHeight - minimumHeight));
    }

    internal sealed class IslandPreparedMaterialTextures
    {
        internal readonly bool loadedFromCache;
        internal readonly IslandMaterialColours colours;
        internal readonly IslandPreparedMaterialTexture dirt;
        internal readonly IslandPreparedMaterialTexture forestFloor;
        internal readonly IslandPreparedMaterialTexture rock;
        internal readonly IslandPreparedMaterialTexture riverBed;
        internal readonly IslandPreparedMaterialTexture beach;
        internal readonly IslandPreparedMaterialTexture fallenStones;
        internal readonly IslandPreparedMaterialTexture treeBark;
        internal readonly IslandPreparedMaterialTexture road;

        internal IslandPreparedMaterialTextures(
            IslandMaterialColours colours,
            IslandPreparedMaterialTexture dirt,
            IslandPreparedMaterialTexture forestFloor,
            IslandPreparedMaterialTexture rock,
            IslandPreparedMaterialTexture riverBed,
            IslandPreparedMaterialTexture beach,
            IslandPreparedMaterialTexture fallenStones,
            IslandPreparedMaterialTexture treeBark,
            IslandPreparedMaterialTexture road,
            bool loadedFromCache = false)
        {
            this.loadedFromCache = loadedFromCache;
            this.colours = colours;
            this.dirt = dirt ?? throw new ArgumentNullException(nameof(dirt));
            this.forestFloor = forestFloor ?? throw new ArgumentNullException(nameof(forestFloor));
            this.rock = rock ?? throw new ArgumentNullException(nameof(rock));
            this.riverBed = riverBed ?? throw new ArgumentNullException(nameof(riverBed));
            this.beach = beach ?? throw new ArgumentNullException(nameof(beach));
            this.fallenStones = fallenStones ?? throw new ArgumentNullException(nameof(fallenStones));
            this.treeBark = treeBark ?? throw new ArgumentNullException(nameof(treeBark));
            this.road = road ?? throw new ArgumentNullException(nameof(road));
        }
    }

    internal readonly struct IslandPreparedForestShrub
    {
        internal readonly Vector3 position;
        internal readonly float yawRadians;
        internal readonly float scale;

        internal IslandPreparedForestShrub(Vector3 position, float yawRadians, float scale)
        {
            this.position = position;
            this.yawRadians = yawRadians;
            this.scale = scale;
        }
    }

    internal sealed class IslandPreparedForestData
    {
        internal readonly HybridForestData hybrid;
        internal readonly IslandPreparedMesh[] fallenLogTiles;
        internal readonly IslandPreparedTreeCollider[][] lod0TrunkColliderTiles;
        internal readonly IslandPreparedTreeCollider[][] lod0LogColliderTiles;
        internal readonly IslandPreparedForestShrub[] edgeShrubs;

        internal IslandPreparedForestData(HybridForestData hybrid,
            IslandPreparedTreeCollider[][] lod0TrunkColliderTiles,
            IslandPreparedTreeCollider[][] lod0LogColliderTiles = null,
            IslandPreparedMesh[] fallenLogTiles = null,
            IslandPreparedForestShrub[] edgeShrubs = null)
        {
            this.hybrid = hybrid ?? throw new ArgumentNullException(nameof(hybrid));
            this.fallenLogTiles = fallenLogTiles ?? new IslandPreparedMesh[64];
            ValidateLength(this.fallenLogTiles, 64);
            ValidateLength(lod0TrunkColliderTiles, ForestTileStreamer.Lod0TileCount);
            this.lod0TrunkColliderTiles = lod0TrunkColliderTiles;
            this.lod0LogColliderTiles = lod0LogColliderTiles
                ?? new IslandPreparedTreeCollider[ForestTileStreamer.Lod0TileCount][];
            ValidateLength(this.lod0LogColliderTiles, ForestTileStreamer.Lod0TileCount);
            this.edgeShrubs = edgeShrubs ?? Array.Empty<IslandPreparedForestShrub>();
        }

        private static void ValidateLength<T>(T[] tiles, int expectedLength)
        {
            if (tiles == null || tiles.Length != expectedLength)
            {
                throw new InvalidOperationException(
                    $"The prepared forest batch must contain {expectedLength} tiles.");
            }
        }
    }

    internal sealed class IslandPreparedColliderHeightMap
    {
        // An 8193-square map in one array remains resident after collection in
        // Unity's Mono runtime. Keep the full-resolution samples in 1 MiB blocks
        // so unloading an island can reclaim them without a huge managed object.
        internal const int SamplesPerBlock = 256 * 1024;
        private const float VerticalSafetyMarginMetres = 1f;
        private readonly float[][] normalizedHeights;

        internal readonly int dimension;
        internal readonly int samplesPerTile;
        internal readonly float verticalOrigin;
        internal readonly float verticalSize;
        internal readonly float minimumHeight;
        internal readonly float maximumHeight;

        internal IslandPreparedColliderHeightMap(
            int mapDimension,
            int tileSamples,
            float[][] heights,
            float terrainWorldSize)
        {
            var expectedDimension = checked(
                TerrainTileStreamer.Lod1Resolution * (tileSamples - 1) + 1);
            if (mapDimension != expectedDimension)
            {
                throw new InvalidOperationException(
                    "The terrain-collider height map dimensions are invalid.");
            }
            ValidateBlocks(heights, checked(mapDimension * mapDimension));
            dimension = mapDimension;
            samplesPerTile = tileSamples;
            normalizedHeights = heights;
            (minimumHeight, maximumHeight) = ScaleHeights(terrainWorldSize);
            verticalOrigin = minimumHeight - VerticalSafetyMarginMetres;
            verticalSize = Math.Max(
                maximumHeight - minimumHeight + VerticalSafetyMarginMetres * 2f,
                VerticalSafetyMarginMetres * 2f);
            NormalizeHeights();
        }

        internal static float[][] AllocateSamples(int count)
        {
            if (count <= 0) throw new ArgumentOutOfRangeException(nameof(count));
            var blocks = new float[(count - 1) / SamplesPerBlock + 1][];
            for (var index = 0; index < blocks.Length; index++)
            {
                blocks[index] = new float[Math.Min(SamplesPerBlock, count)];
                count -= blocks[index].Length;
            }
            return blocks;
        }

        private static void ValidateBlocks(float[][] blocks, int count)
        {
            if (blocks == null || blocks.Length != (count - 1) / SamplesPerBlock + 1)
            {
                throw new InvalidOperationException("The terrain-collider sample blocks are invalid.");
            }
            foreach (var block in blocks)
            {
                var expectedLength = Math.Min(SamplesPerBlock, count);
                if (block == null || block.Length != expectedLength)
                {
                    throw new InvalidOperationException("The terrain-collider sample block length is invalid.");
                }
                count -= block.Length;
            }
        }

        private (float minimum, float maximum) ScaleHeights(float terrainWorldSize)
        {
            var minimum = float.PositiveInfinity;
            var maximum = float.NegativeInfinity;
            foreach (var block in normalizedHeights)
            {
                for (var index = 0; index < block.Length; index++)
                {
                    var height = block[index] * terrainWorldSize;
                    if (float.IsNaN(height) || float.IsInfinity(height))
                    {
                        throw new InvalidOperationException(
                            "The terrain-collider height map contains a non-finite sample.");
                    }
                    block[index] = height;
                    minimum = Math.Min(minimum, height);
                    maximum = Math.Max(maximum, height);
                }
            }
            return (minimum, maximum);
        }

        private void NormalizeHeights()
        {
            foreach (var block in normalizedHeights)
            {
                for (var index = 0; index < block.Length; index++)
                {
                    block[index] = (block[index] - verticalOrigin) / verticalSize;
                }
            }
        }

        private float NormalizedHeightAt(int index) =>
            normalizedHeights[index / SamplesPerBlock][index % SamplesPerBlock];

        internal float[,] CopyTileHeights(Vector2Int tile, bool reverseAxes = false)
        {
            if (tile.x < 0
                || tile.y < 0
                || tile.x >= TerrainTileStreamer.Lod1Resolution
                || tile.y >= TerrainTileStreamer.Lod1Resolution)
            {
                throw new ArgumentOutOfRangeException(nameof(tile));
            }

            var result = new float[samplesPerTile, samplesPerTile];
            var intervalsPerTile = samplesPerTile - 1;
            var sourceX = tile.x * intervalsPerTile;
            var sourceY = tile.y * intervalsPerTile;
            for (var localY = 0; localY < samplesPerTile; localY++)
            {
                var row = reverseAxes ? intervalsPerTile - localY : localY;
                var sourceOffset = (sourceY + row) * dimension + sourceX;
                for (var localX = 0; localX < samplesPerTile; localX++)
                {
                    var column = reverseAxes ? intervalsPerTile - localX : localX;
                    result[localY, localX] = NormalizedHeightAt(sourceOffset + column);
                }
            }
            return result;
        }

        internal float WorldHeightAt(int sampleX, int sampleY)
        {
            if (sampleX < 0 || sampleY < 0 || sampleX >= dimension || sampleY >= dimension)
            {
                throw new ArgumentOutOfRangeException();
            }
            return verticalOrigin
                + NormalizedHeightAt(sampleY * dimension + sampleX) * verticalSize;
        }
    }

    internal sealed class IslandPreparedData : IDisposable
    {
        internal readonly TownPreparedData town;
        internal readonly IslandPreparedWheat wheat;
        internal NativeIslandHandle handle;
        internal readonly bool loadedFromSnapshot;
        internal readonly IslandPreparedSurfaceMaps surfaceMaps;
        internal readonly IslandPreparedSurfaceMaps[] lodSurfaceMaps;
        internal readonly IslandPreparedSeaMask seaMask;
        internal readonly IslandPreparedMesh lod3;
        internal readonly IslandPreparedMesh navigationMesh;
        internal readonly IslandPreparedMesh[] overviewTiles;
        internal readonly IslandPreparedMesh[] riverTiles;
        internal readonly IslandPreparedMesh[] riverRockTiles;
        internal readonly IslandPreparedForestData forest;
        internal readonly IslandPreparedReedTile[] reedTiles;
        internal readonly IslandPreparedMesh[] fernTiles;
        internal readonly IslandPreparedWaterfallFoot[] waterfallFeet;
        internal readonly IslandPreparedColliderHeightMap colliderHeightMap;
        internal readonly IslandPreparedCaves caves;
        internal readonly IslandPreparedBoulderCollider[][] boulderColliders;
        internal readonly LandBirdPerch[] landBirdPerches;
        internal readonly IslandPreparedMaterialTextures materialTextures;

        internal IslandPreparedData(
            IntPtr handle,
            bool loadedFromSnapshot,
            IslandPreparedSurfaceMaps surfaceMaps,
            IslandPreparedSeaMask seaMask,
            IslandPreparedMesh lod3,
            IslandPreparedMesh[] overviewTiles,
            IslandPreparedMesh[] riverTiles,
            IslandPreparedMesh[] riverRockTiles,
            IslandPreparedForestData forest,
            IslandPreparedReedTile[] reedTiles,
            IslandPreparedMesh[] fernTiles,
            IslandPreparedWaterfallFoot[] waterfallFeet,
            IslandPreparedColliderHeightMap colliderHeightMap,
            IslandPreparedMaterialTextures materialTextures,
            IslandPreparedCaves caves = null,
            IslandPreparedBoulderCollider[][] boulderColliders = null, IslandPreparedMesh navigationMesh = null,
            LandBirdPerch[] landBirdPerches = null,
            IslandPreparedSurfaceMaps[] lodSurfaceMaps = null, TownPreparedData town = null,
            IslandPreparedWheat wheat = null)
        {
            if (lodSurfaceMaps == null || lodSurfaceMaps.Length != 2
                || lodSurfaceMaps[0] == null || lodSurfaceMaps[1] == null)
                throw new ArgumentException("Both coarse terrain atlases are required.", nameof(lodSurfaceMaps));
            this.town = town;
            this.wheat = wheat;
            this.handle = new NativeIslandHandle(handle);
            this.loadedFromSnapshot = loadedFromSnapshot;
            this.surfaceMaps = surfaceMaps;
            this.lodSurfaceMaps = lodSurfaceMaps;
            this.seaMask = seaMask;
            this.lod3 = lod3;
            this.navigationMesh = navigationMesh;
            this.landBirdPerches = landBirdPerches ?? Array.Empty<LandBirdPerch>();
            this.overviewTiles = overviewTiles;
            this.riverTiles = riverTiles;
            this.riverRockTiles = riverRockTiles;
            this.forest = forest ?? throw new ArgumentNullException(nameof(forest));
            if (reedTiles == null || reedTiles.Length != ReedTileStreamer.TileCount)
            {
                throw new ArgumentException("The prepared reed owner grid is invalid.", nameof(reedTiles));
            }
            this.reedTiles = reedTiles;
            if (fernTiles == null || fernTiles.Length != FernTileStreamer.TileCount)
            {
                throw new ArgumentException("The prepared fern owner grid is invalid.", nameof(fernTiles));
            }
            this.fernTiles = fernTiles;
            this.waterfallFeet = waterfallFeet;
            this.colliderHeightMap = colliderHeightMap;
            this.caves = caves ?? IslandPreparedCaves.Empty;
            this.boulderColliders = boulderColliders
                ?? new IslandPreparedBoulderCollider[TerrainTileStreamer.Lod1Resolution * TerrainTileStreamer.Lod1Resolution][];
            this.materialTextures = materialTextures
                ?? throw new ArgumentNullException(nameof(materialTextures));
        }

        internal NativeIslandHandle TakeHandle()
        {
            var result = handle;
            handle = null;
            return result;
        }

        public void Dispose()
        {
            handle?.Dispose();
            handle = null;
        }
    }
}
