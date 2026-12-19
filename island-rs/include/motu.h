#ifndef MOTU_RUST_H
#define MOTU_RUST_H

#include <stdint.h>

#ifdef _WIN32
#define MOTU_EXPORT __declspec(dllimport)
#else
#define MOTU_EXPORT
#endif

#ifdef __cplusplus
extern "C" {
#endif

typedef struct { float x, y, z; } Vector3Export;
typedef struct { float x, y, z, w; } Vector4Export;
typedef struct { float x, y; } Vector2Export;
/* Cave ABI revision 1: dimensions in metres, angles in degrees. */
typedef struct {
    uint32_t enabled;
    uint32_t seed_offset;
    uint32_t maximum_caves;
    uint32_t candidate_limit;
    float spacing;
    float entrance_width;
    float entrance_height;
    float minimum_face_slope;
    float minimum_face_height;
    float approach_slope;
    float approach_length;
    float side_margin;
    float approach_step;
    float route_radius;
    float roof_cover;
    float side_cover;
    float transition_length;
    float length_min;
    float length_max;
    float width_min;
    float width_max;
    float height_min;
    float height_max;
    float floor_slope;
    float chamber_width;
    float chamber_height;
    float broad_amplitude;
    float broad_period;
    float fine_amplitude;
    float fine_period;
    float floor_roughness;
    float sea_clearance;
    float voxel_size;
} MotuCaveOptions;
/* Additive network options; maximum_branches=0 keeps a single passage. */
typedef struct {
    uint32_t maximum_branches;
    float branch_length_min, branch_length_max, chamber_scale;
} MotuCaveNetworkOptions;
typedef struct {
    uint32_t enabled;
    /* Main ending chance doubles per child generation, up to 1. Branch chance is independent. */
    float end_probability, branch_probability, step_metres, turn_degrees, width_variation;
} MotuCaveWalkOptions;
typedef struct {
    uint64_t id;
    Vector3Export entrance;
    Vector2Export inward;
    Vector3Export chamber;
    Vector2Export minimum, maximum;
    uint32_t chunk_count;
} MotuCaveInfo;
typedef struct {
    uint32_t examined, approach_rejected, face_rejected, cover_rejected;
    uint32_t hazard_rejected, spacing_rejected, accepted;
} MotuCaveStats;
typedef struct {
    float maxZ, waterRatio, slopeMultiplier, coastalSlopeMultiplier;
    float continentalNoiseFrequency, detailNoiseFrequency;
    float hydraulicErosionStrength, hydraulicDepositionStrength;
    float hydraulicDepositionSlopeDegrees;
    float riverSourceCatchmentHectares, riverSourceSteepCatchmentMultiplier;
    float riverSourceElevationBoost;
    float riverSourceWidthMetres, riverMaximumWidthMetres;
    float riverSourceDepthMetres, riverMaximumDepthMetres;
    float continentalNoiseStrength, detailNoiseStrength, landMassOffset;
    float initialSoilDepthMetres;
    /* Extra final seabed drop / horizontal distance from land, in [0, 1]. */
    float seabedDepthDistanceRatio;
} MotuOptions;
/* Shared axis/radius description: capsules for standing trunks, boxes for logs.
 * All positions and radii use normalized island coordinates. */
typedef struct {
    Vector3Export bottom, top;
    Vector2Export owner;
    float radius;
} ForestTrunkColliderExport;
typedef struct {
    void *handle;
    const ForestTrunkColliderExport *data;
    int32_t length;
} ExportForestTrunkColliders;
typedef struct {
    void *handle;
    const Vector4Export *data; /* XYZ centre, W radius */
    int32_t length;
} ExportBoulderColliders;
/* Forest options use the same natural C layout as Rust's repr(C) block. */
typedef struct {
    float patchSizeMetres;
    float noiseThreshold;
    uint8_t noiseOctaves;
    float snowlineMetres;
    uint8_t prototypeCount;
    float minimumScale, maximumScale;
    float fallenLogDensity;
} MotuForestOptions;
/* Optional experimental forest controls. Legacy MotuForestOptions stays 32 bytes. */
typedef struct { float latitudeDegrees, altitudeCooling; uint32_t variantsPerSpecies; } MotuHybridForestOptions;
/* Coastal API v1: square sections, normalized to their world size. Native X
 * follows the periodic strip; Y=0 is seaward and Y=1 is inland. Keep all fields
 * except sectionIndex identical across sections generated with the same seed. */
typedef struct {
    uint32_t sectionIndex, sectionCount, seamSegments;
    float seamBlendWidth, seamRidgeHeight;
} MotuCoastalStripOptions;
typedef struct { Vector3Export anchor; float yawRadians, scale; uint32_t prototype; } MotuHybridTreeInstance;

typedef struct {
    float bankWidthMetres, patchSizeMetres, coverageThreshold, spacingMetres;
    float rushRatio, minimumHeightMetres, maximumHeightMetres, maximumSlopeDegrees;
} MotuReedOptions;
typedef struct {
    float barkClearanceMetres, outerRadiusMetres, spacingMetres, patchSizeMetres;
    float coverageThreshold, minimumLengthMetres, maximumLengthMetres, maximumSlopeDegrees;
} MotuFernOptions;
typedef struct { const Vector3Export *data; int32_t length; } Vector3ExportArray;
typedef struct { const Vector4Export *data; int32_t length; } Vector4ExportArray;
typedef struct { const Vector2Export *data; int32_t length; } Vector2ExportArray;
typedef struct { const int32_t *data; int32_t length; } TriangleExportArray;
typedef struct { Vector3Export min, max; } ExportArea;
typedef struct {
    void *handle;
    Vector3ExportArray vertices, normals;
    TriangleExportArray triangles;
    Vector2ExportArray uv;
    /* RGBA: dirt strength (stone = 1 - dirt), grass, river bed, coastal sand. */
    Vector4ExportArray material;
    Vector2ExportArray environment;
} ExportMesh;
typedef struct {
    void *handle;
    Vector3ExportArray vertices, normals;
    TriangleExportArray triangles;
    Vector2ExportArray uv;
    Vector4ExportArray material;
    Vector2ExportArray environment;
} ExportMeshWithUV;
typedef struct { ExportMesh *data; int32_t length; } ExportMeshArray;
typedef struct { void *handle; const ExportMesh *data; int32_t length; } ExportMeshGrid;
typedef struct {
    void *handle;
    int32_t width, height;
    const uint8_t *rg;
} ExportSeaMask;
typedef struct {
    Vector3Export position, direction;
    float halfWidth, drop;
} WaterfallFootExport;
typedef struct {
    void *handle;
    const WaterfallFootExport *data;
    int32_t length;
} ExportWaterfallFeet;
typedef struct { int32_t width, height; float *data; float seaLevel; } ExportHeightMapWithSeaLevel;
typedef struct {
    float dirtColour[3], stoneColour[3], sandColour[3];
} MotuMaterialInputs;
typedef struct {
    uint32_t width, height;
    /* normalConvention: 0 OpenGL, 1 DirectX. materialMask bits: rock 0x01,
       river bed 0x02, forest floor 0x04, fallen stones 0x08, dirt 0x10,
       beach 0x20, tree bark 0x40, road 0x80. */
    uint8_t normalConvention, materialMask;
    uint8_t reserved[2];
} MotuMaterialBakeOptions;
typedef struct { uint64_t low, high; } MotuMaterialRevision;
typedef struct { const uint8_t *data; int32_t length; } ByteExportArray;
typedef struct {
    int32_t width, height;
    float physicalTileWidthMetres, physicalTileHeightMetres;
    float minimumHeight, maximumHeight, baseHeight;
    ByteExportArray albedoRgb, normalRgb, heightR16, occlusion;
} ExportMaterialTexture;
typedef struct {
    void *handle;
    ExportMaterialTexture dirt, forestFloor, rock, riverBed, beach, fallenStones, treeBark;
} ExportMaterialTextureSet;
typedef struct { Vector3ExportArray trees, bushes; } ExportDecoration;
typedef struct { int32_t offset; float scale; } TreeMeshPrototype;
typedef struct { const TreeMeshPrototype *prototypes; int32_t length; } TreeMeshPrototypes;
typedef struct { ExportMesh mesh; int32_t *offsets; } ExportTreeBillboards;
typedef struct { ExportTreeBillboards octants[8]; void *offsetsHandle; } ExportTreeBillboardsArray;

/* Writes a generated name as UTF-8 without a terminator. Returns its byte count,
   or zero if output is null or capacity is too small. */
MOTU_EXPORT int32_t GenerateMotuSeaName(uint64_t seed, uint8_t *output, int32_t capacity);

MOTU_EXPORT void *CreateMotu(int32_t seed, const MotuOptions *options);
MOTU_EXPORT void *CreateMotuWithForest(int32_t seed, const MotuOptions *options,
                                        const MotuForestOptions *forestOptions);
MOTU_EXPORT void *CreateMotuWithForestAndReeds(int32_t seed, const MotuOptions *options,
                                               const MotuForestOptions *forestOptions,
                                               const MotuReedOptions *reedOptions);
MOTU_EXPORT void *CreateMotuWithForestReedsAndFerns(int32_t seed, const MotuOptions *options,
                                                    const MotuForestOptions *forestOptions,
                                                    const MotuReedOptions *reedOptions,
                                                    const MotuFernOptions *fernOptions);
MOTU_EXPORT void *LoadMotu(const char *filePath);
MOTU_EXPORT void SaveMotu(const void *handle, const char *filePath);
MOTU_EXPORT void ReleaseMotu(void *handle);
/* Prepare on an exclusive resident island after town grading. Free the JSON
   report with FreeCoastalTownJson. */
MOTU_EXPORT char *PrepareCoastalCartTracks(void *handle, const char *requestJson);
/* Fits crossing landings to solid resident terrain. Free the JSON report
   with FreeCoastalTownJson. The island is borrowed without mutation. */
MOTU_EXPORT char *PrepareCoastalTownBridges(const void *handle, const char *requestJson);
/* Fits the capital pier and paints the shore approach on an exclusive island.
   Call after roads and cart tracks; free the report with FreeCoastalTownJson. */
MOTU_EXPORT char *PrepareCoastalCapitalPier(void *handle, const char *requestJson);
/* Validate and trim field rectangles, then clear their decorations. Prepare
   after roads, footpaths, cart tracks and bridges; free with FreeCoastalTownJson. */
MOTU_EXPORT char *PrepareCoastalWheatFields(void *handle, const char *requestJson);
/* Fit roadside fields and add windbreak trees to the forest on an exclusive island.
   Call after bridges and wheat; free the returned JSON with FreeCoastalTownJson. */
MOTU_EXPORT char *PrepareCoastalRoadsideFields(void *handle, const char *requestJson);
/* Returns the number of painted terrain vertices, or -1 for invalid input. */
MOTU_EXPORT int32_t PaintCoastalTownFootpaths(void *handle, const char *requestJson);
MOTU_EXPORT void FreeCoastalTownJson(char *json);
/* Gravel shared by stair and pier footpaths and cart ruts. */
MOTU_EXPORT int32_t CopyTerrainGravelCoverage(const void *handle, Vector3ExportArray vertices,
                                              float *weights);
MOTU_EXPORT int32_t HasTerrainCartTracks(const void *handle);
MOTU_EXPORT int32_t CopyTerrainCartTrackCoverage(const void *handle, Vector3ExportArray vertices,
                                                float *weights);
MOTU_EXPORT MotuMaterialRevision GetMotuRuntimeMaterialRevision(void);
MOTU_EXPORT uint8_t BakeMotuMaterialTextures(const MotuMaterialInputs *inputs,
                                              const MotuMaterialBakeOptions *options,
                                              ExportMaterialTextureSet *output);
/* Borrow the road texture from a live set baked with mask bit 0x80.
   Its buffers remain owned by the set until ReleaseMaterialTextureSet. */
MOTU_EXPORT uint8_t GetMotuRoadMaterialTexture(const void *handle, ExportMaterialTexture *output);
MOTU_EXPORT void ReleaseMaterialTextureSet(ExportMaterialTextureSet *output);
MOTU_EXPORT void* CreateMotuWithHybridForest(int32_t seed, const MotuOptions* options,
    const MotuForestOptions* forest, const MotuReedOptions* reeds, const MotuFernOptions* ferns,
    const MotuCaveOptions* caves, const MotuCaveNetworkOptions* network, const MotuCaveWalkOptions* walk,
    const MotuHybridForestOptions* hybrid);
MOTU_EXPORT uint32_t GetHybridForestCatalogVersion(void);
MOTU_EXPORT uint32_t GetCoastalStripApiVersion(void);
MOTU_EXPORT uint32_t GetCoastalStripAlgorithmRevision(void);
MOTU_EXPORT uint32_t GetCoastalStripOptionsSize(void);
/* Null blocks use defaults; errors use GetLastCaveGenerationError on this thread.
 * Release a successful section handle with ReleaseMotu. */
MOTU_EXPORT void* CreateMotuWithCoastalStrip(int32_t seed, const MotuOptions* options,
    const MotuForestOptions* forest, const MotuReedOptions* reeds, const MotuFernOptions* ferns,
    const MotuCaveOptions* caves, const MotuCaveNetworkOptions* network, const MotuCaveWalkOptions* walk,
    const MotuHybridForestOptions* hybrid, const MotuCoastalStripOptions* strip);
/* Optional generation feedback. A null strip selects an ordinary island.
 * Supply a separate aligned, zero-initialized 32-bit word per call, or NULL.
 * Keep it alive until return and read it atomically while generation runs.
 * These phase IDs are not percentages. The return value determines success. */
typedef enum {
    MOTU_GENERATION_WAITING = 0, MOTU_GENERATION_LANDFORM = 1,
    MOTU_GENERATION_DRAINAGE = 2, MOTU_GENERATION_VALLEYS = 3,
    MOTU_GENERATION_SLOPES = 4, MOTU_GENERATION_EROSION = 5,
    MOTU_GENERATION_SURFACE_DETAIL = 6, MOTU_GENERATION_RIVERS = 7,
    MOTU_GENERATION_LAKES = 8, MOTU_GENERATION_DISTANT_TERRAIN = 9,
    MOTU_GENERATION_RIVER_BANKS = 10, MOTU_GENERATION_TERRAIN_INDEX = 11,
    MOTU_GENERATION_CAVES = 12, MOTU_GENERATION_ROCKS = 13,
    MOTU_GENERATION_REEDS = 14, MOTU_GENERATION_FOREST = 15,
    MOTU_GENERATION_SHRUBS = 16, MOTU_GENERATION_FERNS = 17,
    MOTU_GENERATION_MATERIALS = 18
} MotuGenerationStage;
MOTU_EXPORT void* CreateMotuWithProgressV1(int32_t seed, const MotuOptions* options,
    const MotuForestOptions* forest, const MotuReedOptions* reeds, const MotuFernOptions* ferns,
    const MotuCaveOptions* caves, const MotuCaveNetworkOptions* network, const MotuCaveWalkOptions* walk,
    const MotuHybridForestOptions* hybrid, const MotuCoastalStripOptions* strip, uint32_t* progress);
/* As above, with normal coastal relief but no final river channels, water
 * meshes or vegetation. Uses the same progress, error and ownership rules. */
MOTU_EXPORT void* CreateMotuPolarCoastalStripV1(int32_t seed, const MotuOptions* options,
    const MotuCaveOptions* caves, const MotuCaveNetworkOptions* network, const MotuCaveWalkOptions* walk,
    const MotuCoastalStripOptions* strip, uint32_t* progress);

/* species 0: broadleaf, 1: pine, 2: palm. Release maps with ReleaseMaterialTextureSet. */
MOTU_EXPORT uint8_t BakeHybridForestBark(uint32_t species, uint32_t resolution,
    ExportMaterialTextureSet* output);
/* Returns 3*N prototypes ordered broadleaf, pine, palm; broadleafCount is N variants per species. */
MOTU_EXPORT uint32_t GetHybridForestInfo(const void *handle, uint32_t *treeCount, uint32_t *broadleafCount);
MOTU_EXPORT uint32_t CopyHybridForestInstances(const void *handle, MotuHybridTreeInstance *output, uint32_t capacity);
/* Catalog v6: wood0, foliage0, wood1, foliage1, wood2, foliage2, shells, twig cards.
   Palm shells/twig cards are owned empty meshes. Material.b: broadleaf=1, pine=0, palm=2.
   Palm material.a is LOD stage 0, 1 or 2 for complementary cross-fades.
   Release every mesh with ReleaseMesh. */
MOTU_EXPORT void CreateHybridForestPrototypeMesh(const void *handle, uint32_t prototype, uint32_t kind, ExportMesh *output);
/* Shared-catalog forest fallen logs only: fixed 8x8 LOD0 owner grid.
   Legacy forest handles return an empty default export. Release with ReleaseMeshGrid. */
MOTU_EXPORT void CreateForestLogMeshGrid(const void *handle, ExportMeshGrid *output);

MOTU_EXPORT void CreateProceduralTree(int32_t seed, ExportMesh *lod0Wood,
                                      ExportMesh *lod0Foliage, ExportMesh *lod1Wood,
                                      ExportMesh *lod1Foliage);
MOTU_EXPORT void CreateSkyDome(ExportMesh *output);
MOTU_EXPORT void GetDecoration(const void *handle, ExportDecoration *output);
/* Unsliced, position-only LOD3 derived from LOD2. Release with ReleaseMesh. */
MOTU_EXPORT void CreateIslandLod3Mesh(const void *handle, ExportMesh *output);
MOTU_EXPORT void CreateMesh(const void *handle, const ExportArea *area, int32_t lod,
                            uint8_t clampSides, ExportMesh *output);
MOTU_EXPORT void CreateSupportMesh(const void *handle, const ExportArea *area, int32_t lod,
                                   ExportMesh *output);
MOTU_EXPORT void ReleaseMesh(ExportMesh *output);
MOTU_EXPORT void CreateMeshGrid(const void *handle, const ExportArea *area, int32_t lod,
                                int32_t divisions, uint8_t clampSides,
                                ExportMeshGrid *output);
MOTU_EXPORT void ReleaseMeshGrid(ExportMeshGrid *output);
MOTU_EXPORT void CreateRiverMesh(const void *handle, const ExportArea *area,
                                 ExportMeshWithUV *output);
MOTU_EXPORT void CreateRiverMeshGrid(const void *handle, const ExportArea *area,
                                     int32_t divisions, ExportMeshGrid *output);
MOTU_EXPORT void ReleaseMeshWithUV(ExportMeshWithUV *output);
MOTU_EXPORT void CreateForestWoodMeshGrid(const void *handle, const ExportArea *area,
                                          int32_t visualLod, int32_t divisions,
                                          ExportMeshGrid *output);
MOTU_EXPORT void CreateForestFoliageMeshGrid(const void *handle, const ExportArea *area,
                                             int32_t visualLod, int32_t divisions,
                                             ExportMeshGrid *output);
MOTU_EXPORT void CreateForestTrunkColliders(const void *handle, ExportForestTrunkColliders *output);
MOTU_EXPORT void CreateForestLogColliders(const void *handle, ExportForestTrunkColliders *output);
MOTU_EXPORT void ReleaseForestTrunkColliders(ExportForestTrunkColliders *output);
MOTU_EXPORT void CreateBoulderColliders(const void *handle, ExportBoulderColliders *output);
MOTU_EXPORT void ReleaseBoulderColliders(ExportBoulderColliders *output);
MOTU_EXPORT void CreateReedMeshGrid(const void *handle, ExportMeshGrid *output);
/* 48-byte compact clump record. Native normalized Z-up roots/normals; sizes in metres. */
typedef struct {
    Vector3Export root, ground_normal;
    float height_metres, width_metres, variant, tint, stiffness, phase;
} ReedInstanceData;
typedef struct {
    void *handle;
    const ReedInstanceData *data;
    uint32_t length;
    const uint32_t *tile_offsets;
    uint32_t tile_offsets_length;
    uint32_t tile_resolution;
} ExportReedInstances;
/* Fixed 64x64 owner grid; tile i uses [tile_offsets[i], tile_offsets[i+1]).
   Release every successful export, including an empty grid, exactly once. */
MOTU_EXPORT void CreateReedInstances(const void *handle, ExportReedInstances *output);
MOTU_EXPORT void ReleaseReedInstances(ExportReedInstances *output);
MOTU_EXPORT void CreateFernMeshGrid(const void *handle, ExportMeshGrid *output);
MOTU_EXPORT void CreateWaterfallFeet(const void *handle, ExportWaterfallFeet *output);
MOTU_EXPORT void ReleaseWaterfallFeet(ExportWaterfallFeet *output);
MOTU_EXPORT ExportHeightMapWithSeaLevel *CreateHeightMap(const void *handle, int32_t resolution);
MOTU_EXPORT void ReleaseHeightMap(ExportHeightMapWithSeaLevel *map);
MOTU_EXPORT ExportHeightMapWithSeaLevel *CreateTerrainColliderHeightMap(
    const void *handle, int32_t samplesPerTile);
MOTU_EXPORT void ReleaseTerrainColliderHeightMap(ExportHeightMapWithSeaLevel *map);
MOTU_EXPORT uint8_t *CreateNormalMap(const void *handle, int32_t lod, int32_t dimension);
MOTU_EXPORT void ReleaseNormalMap(uint8_t *data);
MOTU_EXPORT uint8_t *CreateNormalMap3DC(const void *handle, int32_t lod, int32_t dimension);
MOTU_EXPORT void ReleaseNormalMap3DC(uint8_t *data);
MOTU_EXPORT uint32_t *ExportFoliageData(const void *handle, int32_t dimension);
MOTU_EXPORT void ReleaseFoliageData(uint32_t *data);
MOTU_EXPORT float *CreateSeaDepthMap(const void *handle, int32_t dimension);
MOTU_EXPORT void ReleaseSeaDepthMap(float *data);
MOTU_EXPORT void CreateSeaMask(const void *handle, int32_t dimension, ExportSeaMask *output);
MOTU_EXPORT void ReleaseSeaMask(ExportSeaMask *output);
MOTU_EXPORT void CreateTreeBillboards(const void *handle, const TreeMeshPrototypes *input,
                                      ExportTreeBillboardsArray *output);
MOTU_EXPORT void ReleaseTreeBillboards(ExportTreeBillboardsArray *output);
MOTU_EXPORT void ReleaseMeshes(ExportMeshArray *output);
MOTU_EXPORT void SetLogFile(const char *path);

MOTU_EXPORT uint32_t CaveAlgorithmRevision(void);
/* Borrowed UTF-8 error; copy before the next cave generation call on this thread. */
MOTU_EXPORT const char* GetLastCaveGenerationError(void);
MOTU_EXPORT void* CreateMotuWithCaves(int32_t seed, const MotuOptions* options,
    const MotuForestOptions* forest, const MotuReedOptions* reeds,
    const MotuFernOptions* ferns, const MotuCaveOptions* caves);
MOTU_EXPORT void* CreateMotuWithCaveNetworks(int32_t seed, const MotuOptions* options,
    const MotuForestOptions* forest, const MotuReedOptions* reeds,
    const MotuFernOptions* ferns, const MotuCaveOptions* caves, const MotuCaveNetworkOptions* network);
MOTU_EXPORT void* CreateMotuWithCaveWalks(int32_t seed, const MotuOptions* options,
    const MotuForestOptions* forest, const MotuReedOptions* reeds,
    const MotuFernOptions* ferns, const MotuCaveOptions* caves,
    const MotuCaveNetworkOptions* network, const MotuCaveWalkOptions* walk);

MOTU_EXPORT uint32_t GetCaveBranchCount(const void* handle, uint32_t cave);
MOTU_EXPORT uint32_t GetCaveBranchNodeCount(const void* handle, uint32_t cave, uint32_t branch);
MOTU_EXPORT uint8_t GetCaveBranchNode(const void* handle, uint32_t cave, uint32_t branch,
    uint32_t node, Vector3Export* output);
MOTU_EXPORT uint32_t GetCaveCount(const void* handle);
MOTU_EXPORT uint8_t GetCaveStats(const void* handle, MotuCaveStats* output);
MOTU_EXPORT uint8_t GetCaveInfo(const void* handle, uint32_t cave, MotuCaveInfo* output);
MOTU_EXPORT uint8_t CreateCaveMesh(const void* handle, uint32_t cave, uint32_t chunk, ExportMesh* output);
/* Floor decoration, UV0.y=3, no collision. Successful exports may be empty. */
MOTU_EXPORT uint8_t CreateCaveFloorStoneMesh(const void* handle, uint32_t cave, ExportMesh* output);
/* Release every successful cave mesh export with ReleaseMesh. */

#ifdef __cplusplus
}
#endif

#endif
