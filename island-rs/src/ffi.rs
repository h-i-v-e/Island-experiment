#![allow(
    non_snake_case,
    clippy::cast_possible_wrap,
    clippy::cast_ptr_alignment,
    clippy::cast_sign_loss,
    clippy::missing_safety_doc
)]

mod abi;
#[cfg(feature = "surface-atlas")]
mod atlas_snapshot;
mod caves;
mod coastal_strip;
mod coastal_town;
mod coastal_bridges;
mod coastal_pier;
mod coastal_road_decorations;
mod coastal_roadside_fields;
mod coastal_wheat;
mod desert;
mod hybrid_forest;
mod prepared_snapshot;
mod reed_instances;
mod river_banks;
mod timber;
mod sea_names;
mod surface_atlas;
mod terrain_surface;
mod terrain_peak;
mod wildlife_coast;

use std::{
    alloc::{Layout, alloc, dealloc, handle_alloc_error},
    ffi::{CStr, c_char, c_void},
    io,
    mem::{align_of, size_of},
    path::PathBuf,
    ptr,
};

use crate::ferns::{FERN_TILE_RESOLUTION, FernMeshTile};
use crate::forest::{ForestMeshKind, ForestMeshTile, ForestTrunkCollider};
use crate::procedural_textures::{
    IslandMaterialKind, LinearRgb, MaterialSelection, NormalConvention, RuntimeMaterialBakeOptions,
    RuntimeMaterialInputs, TextureSet, bake_island_materials, runtime_material_revision,
};
use crate::reeds::{REED_TILE_RESOLUTION, ReedMeshTile};
use crate::{
    BoundingBox, CloudWeatherMap, FernOptions, ForestOptions, GenerationMethod,
    ISLAND_WORLD_METRES, Island, IslandOptions, Mesh, ReedOptions, SeaMask, SurfaceMaps, Vec2,
    Vec3, Vec4, generate_cloud_weather_map, generate_sky_dome, generate_tree,
};

const _: () = {
    assert!(size_of::<Vec2>() == size_of::<[f32; 2]>());
    assert!(align_of::<Vec2>() == align_of::<f32>());
    assert!(size_of::<Vec3>() == size_of::<[f32; 3]>());
    assert!(align_of::<Vec3>() == align_of::<f32>());
    assert!(size_of::<Vec4>() == size_of::<[f32; 4]>());
};

#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct MotuOptions {
    pub maxZ: f32,
    pub waterRatio: f32,
    pub slopeMultiplier: f32,
    pub coastalSlopeMultiplier: f32,
    // These frequencies reuse two retired ABI slots so existing active fields
    // retain their historical offsets.
    pub continentalNoiseFrequency: f32,
    pub detailNoiseFrequency: f32,
    pub hydraulicErosionStrength: f32,
    pub hydraulicDepositionStrength: f32,
    pub hydraulicDepositionSlopeDegrees: f32,
    pub riverSourceCatchmentHectares: f32,
    pub riverSourceSteepCatchmentMultiplier: f32,
    pub riverSourceElevationBoost: f32,
    pub riverSourceWidthMetres: f32,
    pub riverMaximumWidthMetres: f32,
    pub riverSourceDepthMetres: f32,
    pub riverMaximumDepthMetres: f32,
    pub continentalNoiseStrength: f32,
    pub detailNoiseStrength: f32,
    pub landMassOffset: f32,
    pub initialSoilDepthMetres: f32,
    pub seabedDepthDistanceRatio: f32,
}

const _: () = assert!(size_of::<MotuOptions>() == size_of::<[f32; 21]>());

#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct MotuForestOptions {
    pub patchSizeMetres: f32,
    pub noiseThreshold: f32,
    pub noiseOctaves: u8,
    pub snowlineMetres: f32,
    pub prototypeCount: u8,
    pub minimumScale: f32,
    pub maximumScale: f32,
    pub fallenLogDensity: f32,
}

const _: () = {
    assert!(size_of::<MotuForestOptions>() == size_of::<[u8; 32]>());
    assert!(align_of::<MotuForestOptions>() == align_of::<f32>());
};

impl From<MotuOptions> for IslandOptions {
    fn from(value: MotuOptions) -> Self {
        Self {
            max_height: value.maxZ,
            water_ratio: value.waterRatio,
            slope_multiplier: value.slopeMultiplier,
            coastal_slope_multiplier: value.coastalSlopeMultiplier,
            continental_noise_frequency: value.continentalNoiseFrequency,
            continental_noise_strength: value.continentalNoiseStrength,
            detail_noise_frequency: value.detailNoiseFrequency,
            detail_noise_strength: value.detailNoiseStrength,
            land_mass_offset: value.landMassOffset,
            initial_soil_depth_metres: value.initialSoilDepthMetres,
            seabed_depth_distance_ratio: value.seabedDepthDistanceRatio,
            hydraulic_erosion_strength: value.hydraulicErosionStrength,
            hydraulic_deposition_strength: value.hydraulicDepositionStrength,
            hydraulic_deposition_slope_degrees: value.hydraulicDepositionSlopeDegrees,
            river_source_catchment_hectares: value.riverSourceCatchmentHectares,
            river_source_steep_catchment_multiplier: value.riverSourceSteepCatchmentMultiplier,
            river_source_elevation_boost: value.riverSourceElevationBoost,
            river_source_width_metres: value.riverSourceWidthMetres,
            river_maximum_width_metres: value.riverMaximumWidthMetres,
            river_source_depth_metres: value.riverSourceDepthMetres,
            river_maximum_depth_metres: value.riverMaximumDepthMetres,
            ..Self::default()
        }
    }
}

impl From<MotuForestOptions> for ForestOptions {
    fn from(value: MotuForestOptions) -> Self {
        Self {
            patch_size_metres: value.patchSizeMetres,
            noise_threshold: value.noiseThreshold,
            noise_octaves: value.noiseOctaves,
            snowline_metres: value.snowlineMetres,
            prototype_count: value.prototypeCount,
            minimum_scale: value.minimumScale,
            maximum_scale: value.maximumScale,
            fallen_log_density: value.fallenLogDensity,
            hybrid: None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct MotuReedOptions {
    pub bankWidthMetres: f32,
    pub patchSizeMetres: f32,
    pub coverageThreshold: f32,
    pub spacingMetres: f32,
    pub rushRatio: f32,
    pub minimumHeightMetres: f32,
    pub maximumHeightMetres: f32,
    pub maximumSlopeDegrees: f32,
}

const _: () = assert!(size_of::<MotuReedOptions>() == size_of::<[f32; 8]>());

impl From<MotuReedOptions> for ReedOptions {
    fn from(value: MotuReedOptions) -> Self {
        Self {
            bank_width_metres: value.bankWidthMetres,
            patch_size_metres: value.patchSizeMetres,
            coverage_threshold: value.coverageThreshold,
            spacing_metres: value.spacingMetres,
            rush_ratio: value.rushRatio,
            minimum_height_metres: value.minimumHeightMetres,
            maximum_height_metres: value.maximumHeightMetres,
            maximum_slope_degrees: value.maximumSlopeDegrees,
        }
    }
}

#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct MotuFernOptions {
    pub barkClearanceMetres: f32,
    pub outerRadiusMetres: f32,
    pub spacingMetres: f32,
    pub patchSizeMetres: f32,
    pub coverageThreshold: f32,
    pub minimumLengthMetres: f32,
    pub maximumLengthMetres: f32,
    pub maximumSlopeDegrees: f32,
}

const _: () = assert!(size_of::<MotuFernOptions>() == size_of::<[f32; 8]>());

impl From<MotuFernOptions> for FernOptions {
    fn from(value: MotuFernOptions) -> Self {
        Self {
            bark_clearance_metres: value.barkClearanceMetres,
            outer_radius_metres: value.outerRadiusMetres,
            spacing_metres: value.spacingMetres,
            patch_size_metres: value.patchSizeMetres,
            coverage_threshold: value.coverageThreshold,
            minimum_length_metres: value.minimumLengthMetres,
            maximum_length_metres: value.maximumLengthMetres,
            maximum_slope_degrees: value.maximumSlopeDegrees,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct Vector3ExportArray {
    pub data: *const Vec3,
    pub length: i32,
}

#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct Vector4ExportArray {
    pub data: *const Vec4,
    pub length: i32,
}

#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct Vector2ExportArray {
    pub data: *const Vec2,
    pub length: i32,
}

#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct TriangleExportArray {
    pub data: *const i32,
    pub length: i32,
}

#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct ExportArea {
    pub min: Vec3,
    pub max: Vec3,
}

impl From<ExportArea> for BoundingBox {
    fn from(value: ExportArea) -> Self {
        Self::new(value.min, value.max)
    }
}

#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct ExportMesh {
    pub handle: *mut c_void,
    pub vertices: Vector3ExportArray,
    pub normals: Vector3ExportArray,
    pub triangles: TriangleExportArray,
    pub uv: Vector2ExportArray,
    pub material: Vector4ExportArray,
    pub environment: Vector2ExportArray,
}

#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct ExportMeshWithUv {
    pub handle: *mut c_void,
    pub vertices: Vector3ExportArray,
    pub normals: Vector3ExportArray,
    pub triangles: TriangleExportArray,
    pub uv: Vector2ExportArray,
    pub material: Vector4ExportArray,
    pub environment: Vector2ExportArray,
}

#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct ExportSurfaceMaps {
    pub handle: *mut c_void,
    pub width: i32,
    pub height: i32,
    pub normalRgb: *const u8,
    pub occlusion: *const u8,
}

#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct ExportSeaMask {
    pub handle: *mut c_void,
    pub width: i32,
    pub height: i32,
    pub rgba: *const u8,
}

#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct ExportCloudWeatherMap {
    pub handle: *mut c_void,
    pub width: i32,
    pub height: i32,
    pub rgba: *const u8,
}

#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct MotuMaterialInputs {
    pub dirtColour: [f32; 3],
    pub stoneColour: [f32; 3],
    pub sandColour: [f32; 3],
}

#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct MotuMaterialBakeOptions {
    pub width: u32,
    pub height: u32,
    pub normalConvention: u8,
    pub materialMask: u8,
    pub reserved: [u8; 2],
}

#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct MotuMaterialRevision {
    pub low: u64,
    pub high: u64,
}

const _: () = assert!(size_of::<MotuMaterialRevision>() == size_of::<[u64; 2]>());

#[unsafe(no_mangle)]
pub extern "C" fn GetMotuRuntimeMaterialRevision() -> MotuMaterialRevision {
    let [low, high] = runtime_material_revision();
    MotuMaterialRevision { low, high }
}

impl Default for MotuMaterialBakeOptions {
    fn default() -> Self {
        Self {
            width: 1024,
            height: 1024,
            normalConvention: 1,
            materialMask: 0x7f,
            reserved: [0; 2],
        }
    }
}

const _: () = {
    assert!(size_of::<MotuMaterialInputs>() == size_of::<[f32; 9]>());
    assert!(size_of::<MotuMaterialBakeOptions>() == 12);
};

#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct ByteExportArray {
    pub data: *const u8,
    pub length: i32,
}

#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct ExportMaterialTexture {
    pub width: i32,
    pub height: i32,
    pub physicalTileWidthMetres: f32,
    pub physicalTileHeightMetres: f32,
    pub minimumHeight: f32,
    pub maximumHeight: f32,
    pub baseHeight: f32,
    pub albedoRgb: ByteExportArray,
    pub normalRgb: ByteExportArray,
    pub heightR16: ByteExportArray,
    pub occlusion: ByteExportArray,
}

#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct ExportMaterialTextureSet {
    pub handle: *mut c_void,
    pub dirt: ExportMaterialTexture,
    pub forestFloor: ExportMaterialTexture,
    pub rock: ExportMaterialTexture,
    pub riverBed: ExportMaterialTexture,
    pub beach: ExportMaterialTexture,
    pub fallenStones: ExportMaterialTexture,
    pub treeBark: ExportMaterialTexture,
}

#[derive(Debug)]
struct FfiMaterialTexture {
    width: i32,
    height: i32,
    physical_tile_width_metres: f32,
    physical_tile_height_metres: f32,
    minimum_height: f32,
    maximum_height: f32,
    base_height: f32,
    albedo_rgb: Vec<u8>,
    normal_rgb: Vec<u8>,
    height_r16: Vec<u8>,
    occlusion: Vec<u8>,
}

#[derive(Debug, Default)]
struct FfiMaterialTextureSet {
    dirt: Option<FfiMaterialTexture>,
    forest_floor: Option<FfiMaterialTexture>,
    rock: Option<FfiMaterialTexture>,
    river_bed: Option<FfiMaterialTexture>,
    beach: Option<FfiMaterialTexture>,
    fallen_stones: Option<FfiMaterialTexture>,
    tree_bark: Option<FfiMaterialTexture>,
    road: Option<FfiMaterialTexture>,
}

#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct ExportMeshArray {
    pub data: *mut ExportMesh,
    pub length: i32,
}

#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct ExportMeshGrid {
    pub handle: *mut c_void,
    pub data: *const ExportMesh,
    pub length: i32,
}

#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct WaterfallFootExport {
    pub position: Vec3,
    pub direction: Vec3,
    pub half_width: f32,
    pub drop: f32,
}

#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct ExportWaterfallFeet {
    pub handle: *mut c_void,
    pub data: *const WaterfallFootExport,
    pub length: i32,
}

const _: () = assert!(size_of::<WaterfallFootExport>() == size_of::<[f32; 8]>());

#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct ForestTrunkColliderExport {
    pub bottom: Vec3,
    pub top: Vec3,
    pub owner: Vec2,
    pub radius: f32,
}

impl From<ForestTrunkCollider> for ForestTrunkColliderExport {
    fn from(value: ForestTrunkCollider) -> Self {
        Self {
            bottom: value.bottom,
            top: value.top,
            owner: value.owner,
            radius: value.radius,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct ExportForestTrunkColliders {
    pub handle: *mut c_void,
    pub data: *const ForestTrunkColliderExport,
    pub length: i32,
}

const _: () = assert!(size_of::<ForestTrunkColliderExport>() == size_of::<[f32; 9]>());

#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct ExportBoulderColliders {
    pub handle: *mut c_void,
    pub data: *const Vec4,
    pub length: i32,
}

#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct ExportDecoration {
    pub trees: Vector3ExportArray,
    pub bushes: Vector3ExportArray,
}

const _: () = assert!(size_of::<ExportDecoration>() == size_of::<Vector3ExportArray>() * 2);

#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct TreeMeshPrototype {
    pub offset: i32,
    pub scale: f32,
}

#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct TreeMeshPrototypes {
    pub prototypes: *const TreeMeshPrototype,
    pub length: i32,
}

#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct ExportTreeBillboards {
    pub mesh: ExportMesh,
    pub offsets: *mut i32,
}

#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct ExportTreeBillboardsArray {
    pub octants: [ExportTreeBillboards; 8],
    pub offsetsHandle: *mut c_void,
}

struct BillboardOffsets([Vec<i32>; 8]);

#[derive(Debug)]
#[repr(C)]
pub struct ExportHeightMapWithSeaLevel {
    pub width: i32,
    pub height: i32,
    pub data: *mut f32,
    pub seaLevel: f32,
}

const TERRAIN_COLLIDER_TILE_COUNT: i32 = 64;
const MIN_TERRAIN_COLLIDER_SAMPLES_PER_TILE: i32 = 33;
const MAX_TERRAIN_COLLIDER_SAMPLES_PER_TILE: i32 = 129;
// Forest grids own one `ExportedMesh` allocation per tile. Keep malformed or
// hostile ABI requests bounded before the fixed-grid owner is allocated.
const MAX_FOREST_GRID_DIVISIONS: usize = 256;

fn terrain_collider_heightmap_dimension(samples_per_tile: i32) -> Option<i32> {
    let intervals_per_tile = samples_per_tile.checked_sub(1)?;
    let intervals_per_tile = u32::try_from(intervals_per_tile).ok()?;
    if !(MIN_TERRAIN_COLLIDER_SAMPLES_PER_TILE..=MAX_TERRAIN_COLLIDER_SAMPLES_PER_TILE)
        .contains(&samples_per_tile)
        || !intervals_per_tile.is_power_of_two()
    {
        return None;
    }

    TERRAIN_COLLIDER_TILE_COUNT
        .checked_mul(i32::try_from(intervals_per_tile).ok()?)?
        .checked_add(1)
}

fn forest_grid_arguments(
    area: *const ExportArea,
    visual_lod: i32,
    divisions: i32,
) -> Option<(BoundingBox, usize, usize, usize)> {
    let visual_lod = usize::try_from(visual_lod).ok()?;
    if visual_lod > 2 {
        return None;
    }
    let divisions = usize::try_from(divisions).ok()?;
    if divisions == 0 || divisions > MAX_FOREST_GRID_DIVISIONS {
        return None;
    }
    let tile_count = divisions.checked_mul(divisions)?;
    i32::try_from(tile_count).ok()?;

    let bounds = if area.is_null() {
        BoundingBox::default()
    } else {
        // SAFETY: the caller promises a readable ExportArea when non-null.
        unsafe { (*area).into() }
    };
    let finite = [
        bounds.min.x,
        bounds.min.y,
        bounds.min.z,
        bounds.max.x,
        bounds.max.y,
        bounds.max.z,
    ]
    .into_iter()
    .all(f32::is_finite);
    if !finite
        || bounds.max.x <= bounds.min.x
        || bounds.max.y <= bounds.min.y
        || bounds.max.z < bounds.min.z
    {
        return None;
    }
    Some((bounds, visual_lod, divisions, tile_count))
}

#[repr(C)]
struct BufferHeader {
    length: usize,
}

fn buffer_layout<T>(length: usize) -> Layout {
    let alignment = align_of::<BufferHeader>().max(align_of::<T>());
    let size = size_of::<BufferHeader>()
        .checked_add(
            size_of::<T>()
                .checked_mul(length)
                .expect("buffer size overflow"),
        )
        .expect("buffer size overflow");
    Layout::from_size_align(size.max(1), alignment).expect("valid buffer layout")
}

fn leak_buffer<T: Copy>(data: &[T]) -> *mut T {
    let layout = buffer_layout::<T>(data.len());
    // SAFETY: layout is non-zero and valid. Allocation failure is delegated to
    // the standard allocation error handler.
    let allocation = unsafe { alloc(layout) };
    if allocation.is_null() {
        handle_alloc_error(layout);
    }
    // SAFETY: allocation has room for the header followed by every T element.
    unsafe {
        allocation
            .cast::<BufferHeader>()
            .write(BufferHeader { length: data.len() });
        let output = allocation.add(size_of::<BufferHeader>()).cast::<T>();
        ptr::copy_nonoverlapping(data.as_ptr(), output, data.len());
        output
    }
}

unsafe fn release_buffer<T>(data: *mut T) {
    if data.is_null() {
        return;
    }
    // SAFETY: pointers accepted here must have been returned by leak_buffer.
    let allocation = unsafe { data.cast::<u8>().sub(size_of::<BufferHeader>()) };
    // SAFETY: allocation starts with a BufferHeader initialized by leak_buffer.
    let length = unsafe { allocation.cast::<BufferHeader>().read().length };
    // SAFETY: layout matches the one used by leak_buffer for this T and length.
    unsafe { dealloc(allocation, buffer_layout::<T>(length)) };
}

fn length_i32(length: usize) -> i32 {
    i32::try_from(length).unwrap_or(i32::MAX)
}

struct ExportedMesh {
    mesh: Mesh,
    material: Vec<Vec4>,
    environment: Vec<Vec2>,
}

fn export_mesh(mesh: Mesh, material: Vec<Vec4>, environment: Vec<Vec2>) -> ExportMesh {
    debug_assert!(material.is_empty() || material.len() == mesh.vertices.len());
    debug_assert!(environment.is_empty() || environment.len() == mesh.vertices.len());
    let owner = Box::new(ExportedMesh {
        mesh,
        material,
        environment,
    });
    let handle = Box::into_raw(owner);
    // SAFETY: handle remains owned by the caller until ReleaseMesh.
    let owner = unsafe { &*handle };
    let mesh = &owner.mesh;
    ExportMesh {
        handle: handle.cast(),
        vertices: Vector3ExportArray {
            data: mesh.vertices.as_ptr(),
            length: length_i32(mesh.vertices.len()),
        },
        normals: Vector3ExportArray {
            data: mesh.normals.as_ptr(),
            length: length_i32(mesh.normals.len()),
        },
        triangles: TriangleExportArray {
            data: mesh.triangles.as_ptr().cast(),
            length: length_i32(mesh.triangles.len()),
        },
        uv: Vector2ExportArray {
            data: mesh.uv.as_ptr(),
            length: length_i32(mesh.uv.len()),
        },
        material: Vector4ExportArray {
            data: owner.material.as_ptr(),
            length: length_i32(owner.material.len()),
        },
        environment: Vector2ExportArray {
            data: owner.environment.as_ptr(),
            length: length_i32(owner.environment.len()),
        },
    }
}

fn export_mesh_grid(
    tiles: Vec<Mesh>,
    material_values: impl Fn(&Mesh) -> Vec<Vec4>,
    environment_values: impl Fn(&Mesh) -> Vec<Vec2>,
) -> ExportMeshGrid {
    let exports: Vec<ExportMesh> = tiles
        .into_iter()
        .map(|tile| {
            let material = material_values(&tile);
            let environment = environment_values(&tile);
            export_mesh(tile, material, environment)
        })
        .collect();
    let owner = Box::new(exports);
    let output = ExportMeshGrid {
        handle: ptr::null_mut(),
        data: owner.as_ptr(),
        length: length_i32(owner.len()),
    };
    ExportMeshGrid {
        handle: Box::into_raw(owner).cast(),
        ..output
    }
}

fn export_forest_mesh_grid(
    tiles: Vec<ForestMeshTile>,
    expected_length: usize,
) -> Option<ExportMeshGrid> {
    if tiles.len() != expected_length {
        return None;
    }
    let exports: Vec<ExportMesh> = tiles
        .into_iter()
        .map(|tile| export_mesh(tile.mesh, tile.material, tile.environment))
        .collect();
    let owner = Box::new(exports);
    let output = ExportMeshGrid {
        handle: ptr::null_mut(),
        data: owner.as_ptr(),
        length: length_i32(owner.len()),
    };
    Some(ExportMeshGrid {
        handle: Box::into_raw(owner).cast(),
        ..output
    })
}

fn export_reed_mesh_grid(tiles: Vec<ReedMeshTile>) -> ExportMeshGrid {
    let exports: Vec<ExportMesh> = tiles
        .into_iter()
        .map(|tile| export_mesh(tile.mesh, tile.material, tile.environment))
        .collect();
    let owner = Box::new(exports);
    let output = ExportMeshGrid {
        handle: ptr::null_mut(),
        data: owner.as_ptr(),
        length: length_i32(owner.len()),
    };
    ExportMeshGrid {
        handle: Box::into_raw(owner).cast(),
        ..output
    }
}

fn export_fern_mesh_grid(tiles: Vec<FernMeshTile>) -> ExportMeshGrid {
    let exports: Vec<ExportMesh> = tiles
        .into_iter()
        .map(|tile| export_mesh(tile.mesh, tile.material, tile.environment))
        .collect();
    let owner = Box::new(exports);
    let output = ExportMeshGrid {
        handle: ptr::null_mut(),
        data: owner.as_ptr(),
        length: length_i32(owner.len()),
    };
    ExportMeshGrid {
        handle: Box::into_raw(owner).cast(),
        ..output
    }
}

fn procedural_tree_root_material(mesh: &Mesh) -> Vec<Vec4> {
    vec![Vec4::new(0.0, 0.0, 0.0, 0.5); mesh.vertices.len()]
}

fn encode_foliage_ground_distances(mesh: &mut Mesh, root_height: f32) {
    mesh.uv.clear();
    mesh.uv.extend(mesh.vertices.iter().map(|vertex| {
        Vec2::new(
            ((vertex.z - root_height) * ISLAND_WORLD_METRES).max(0.0),
            0.0,
        )
    }));
}

fn export_surface_maps(maps: Box<SurfaceMaps>) -> ExportSurfaceMaps {
    let handle = Box::into_raw(maps);
    // SAFETY: handle remains owned by the caller until ReleaseSurfaceMaps.
    let maps = unsafe { &*handle };
    ExportSurfaceMaps {
        handle: handle.cast(),
        width: length_i32(maps.width() as usize),
        height: length_i32(maps.height() as usize),
        normalRgb: maps.normal_rgb().as_ptr(),
        occlusion: maps.occlusion().as_ptr(),
    }
}

fn export_sea_mask(mask: Box<SeaMask>) -> ExportSeaMask {
    let handle = Box::into_raw(mask);
    // SAFETY: handle remains owned by the caller until ReleaseSeaMask.
    let mask = unsafe { &*handle };
    ExportSeaMask {
        handle: handle.cast(),
        width: length_i32(mask.width() as usize),
        height: length_i32(mask.height() as usize),
        rgba: mask.rgba().as_ptr(),
    }
}

fn export_cloud_weather_map(map: Box<CloudWeatherMap>) -> ExportCloudWeatherMap {
    let handle = Box::into_raw(map);
    // SAFETY: handle remains owned by the caller until ReleaseCloudWeatherMap.
    let map = unsafe { &*handle };
    ExportCloudWeatherMap {
        handle: handle.cast(),
        width: length_i32(map.resolution() as usize),
        height: length_i32(map.resolution() as usize),
        rgba: map.rgba().as_ptr(),
    }
}

unsafe fn island_ref<'a>(handle: *const c_void) -> Option<&'a Island> {
    // SAFETY: caller promises handle is null or from CreateMotu/LoadMotu.
    unsafe { handle.cast::<Island>().as_ref() }
}

unsafe fn path_from_c(path: *const c_char) -> Option<PathBuf> {
    if path.is_null() {
        return None;
    }
    // SAFETY: caller promises a valid NUL-terminated path string.
    let path = unsafe { CStr::from_ptr(path) };
    Some(PathBuf::from(path.to_string_lossy().into_owned()))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateMotu(seed: i32, options: *const MotuOptions) -> *mut c_void {
    let options = if options.is_null() {
        IslandOptions::default()
    } else {
        // SAFETY: non-null options must point to a readable MotuOptions.
        unsafe { (*options).into() }
    };
    Island::generate(u64::from(seed.cast_unsigned()), options).map_or(ptr::null_mut(), |island| {
        Box::into_raw(Box::new(island)).cast()
    })
}

/// Creates an island using the historical terrain options plus explicit
/// forest controls. `CreateMotu` remains the compatibility entry point and
/// uses validated Rust forest defaults.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateMotuWithForest(
    seed: i32,
    options: *const MotuOptions,
    forest_options: *const MotuForestOptions,
) -> *mut c_void {
    // SAFETY: this compatibility entry point forwards the caller's pointers
    // unchanged and deliberately preserves the historical CPU behavior.
    unsafe {
        CreateMotuWithForestAndMethod(seed, options, forest_options, GenerationMethod::Cpu.tag())
    }
}

/// Creates an island with independent forest and riverbank-vegetation controls.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateMotuWithForestAndReeds(
    seed: i32,
    options: *const MotuOptions,
    forest_options: *const MotuForestOptions,
    reed_options: *const MotuReedOptions,
) -> *mut c_void {
    let options = if options.is_null() {
        IslandOptions::default()
    } else {
        // SAFETY: non-null options points to a readable C option block.
        unsafe { (*options).into() }
    };
    let forest_options = if forest_options.is_null() {
        ForestOptions::default()
    } else {
        // SAFETY: non-null forest_options points to a readable C option block.
        unsafe { (*forest_options).into() }
    };
    let reed_options = if reed_options.is_null() {
        ReedOptions::default()
    } else {
        // SAFETY: non-null reed_options points to a readable C option block.
        unsafe { (*reed_options).into() }
    };
    Island::generate_with_forest_and_reeds(
        u64::from(seed.cast_unsigned()),
        options,
        forest_options,
        reed_options,
    )
    .map_or(ptr::null_mut(), |island| {
        Box::into_raw(Box::new(island)).cast()
    })
}

/// Creates an island with independent forest, riverbank-vegetation, and fern controls.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateMotuWithForestReedsAndFerns(
    seed: i32,
    options: *const MotuOptions,
    forest_options: *const MotuForestOptions,
    reed_options: *const MotuReedOptions,
    fern_options: *const MotuFernOptions,
) -> *mut c_void {
    let options = if options.is_null() {
        IslandOptions::default()
    } else {
        // SAFETY: non-null options points to a readable C option block.
        unsafe { (*options).into() }
    };
    let forest_options = if forest_options.is_null() {
        ForestOptions::default()
    } else {
        // SAFETY: non-null forest_options points to a readable C option block.
        unsafe { (*forest_options).into() }
    };
    let reed_options = if reed_options.is_null() {
        ReedOptions::default()
    } else {
        // SAFETY: non-null reed_options points to a readable C option block.
        unsafe { (*reed_options).into() }
    };
    let fern_options = if fern_options.is_null() {
        FernOptions::default()
    } else {
        // SAFETY: non-null fern_options points to a readable C option block.
        unsafe { (*fern_options).into() }
    };
    Island::generate_with_forest_reeds_and_ferns(
        u64::from(seed.cast_unsigned()),
        options,
        forest_options,
        reed_options,
        fern_options,
    )
    .map_or(ptr::null_mut(), |island| {
        Box::into_raw(Box::new(island)).cast()
    })
}

/// Reports whether a tagged generation method is compiled into this library.
/// Unknown tags are unavailable.
#[unsafe(no_mangle)]
pub extern "C" fn IsMotuGenerationMethodAvailable(generation_method: u8) -> u8 {
    u8::from(
        GenerationMethod::from_tag(generation_method).is_some_and(GenerationMethod::is_available),
    )
}

/// Creates an island with explicit forest controls and generation method.
///
/// Method tags share the stable `GenerationMethod` representation: zero is
/// CPU and one is GPU. Unknown or unavailable methods return a null handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateMotuWithForestAndMethod(
    seed: i32,
    options: *const MotuOptions,
    forest_options: *const MotuForestOptions,
    generation_method: u8,
) -> *mut c_void {
    let Some(generation_method) = GenerationMethod::from_tag(generation_method) else {
        return ptr::null_mut();
    };
    let options = if options.is_null() {
        IslandOptions::default()
    } else {
        // SAFETY: non-null options must point to a readable MotuOptions.
        unsafe { (*options).into() }
    };
    let forest_options = if forest_options.is_null() {
        ForestOptions::default()
    } else {
        // SAFETY: non-null forest_options must point to a readable
        // MotuForestOptions.
        unsafe { (*forest_options).into() }
    };
    Island::generate_with_forest_and_method(
        u64::from(seed.cast_unsigned()),
        options,
        forest_options,
        generation_method,
    )
    .map_or(ptr::null_mut(), |island| {
        Box::into_raw(Box::new(island)).cast()
    })
}

#[unsafe(no_mangle)]
/// Resolves an automatic island's offset using its initial land/sea mask.
/// Explicit generation entry points retain support for fully submerged profiles.
///
/// # Safety
/// Non-null options must point to a readable `MotuOptions` during this call.
pub unsafe extern "C" fn ResolveMotuLandMassOffset(seed: i32, options: *const MotuOptions) -> f32 {
    let options = if options.is_null() {
        IslandOptions::default()
    } else {
        // SAFETY: the caller guarantees readable options for this call.
        unsafe { (*options).into() }
    };
    if options.validate().is_err() {
        return options.land_mass_offset;
    }
    crate::terrain::resolve_land_mass_offset(u64::from(seed.cast_unsigned()), options)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ReleaseMotu(handle: *mut c_void) {
    if !handle.is_null() {
        // SAFETY: handle came from CreateMotu or LoadMotu and is released once.
        drop(unsafe { Box::from_raw(handle.cast::<Island>()) });
    }
}

/// Bakes engine-selected runtime material colours into owned texture buffers.
/// The returned handle owns every pointer until `ReleaseMaterialTextureSet`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn BakeMotuMaterialTextures(
    inputs: *const MotuMaterialInputs,
    options: *const MotuMaterialBakeOptions,
    output: *mut ExportMaterialTextureSet,
) -> u8 {
    if inputs.is_null() || options.is_null() || output.is_null() {
        return 0;
    }
    // SAFETY: all pointers were checked and the caller supplies readable C
    // structs plus one writable output struct for the duration of this call.
    let inputs = unsafe { *inputs };
    // SAFETY: see above.
    let options = unsafe { *options };
    // SAFETY: output is non-null and writable by contract.
    unsafe { *output = ExportMaterialTextureSet::default() };
    if options.width == 0 || options.height == 0 {
        return 0;
    }
    let normal_convention = match options.normalConvention {
        0 => NormalConvention::OpenGl,
        1 => NormalConvention::DirectX,
        _ => return 0,
    };
    let selection = MaterialSelection {
        dirt: options.materialMask & 0x10 != 0,
        forest_floor: options.materialMask & 0x04 != 0,
        rock: options.materialMask & 0x01 != 0,
        river_bed: options.materialMask & 0x02 != 0,
        beach: options.materialMask & 0x20 != 0,
        fallen_stones: options.materialMask & 0x08 != 0,
        tree_bark: options.materialMask & 0x40 != 0,
        road: options.materialMask & 0x80 != 0,
    };
    let request = RuntimeMaterialInputs::new(
        LinearRgb(inputs.dirtColour),
        LinearRgb(inputs.stoneColour),
        LinearRgb(inputs.sandColour),
    );
    let Ok(baked) = bake_island_materials(
        &request,
        &RuntimeMaterialBakeOptions {
            width: Some(options.width),
            height: Some(options.height),
            normal_convention,
            materials: selection,
        },
    ) else {
        return 0;
    };

    let mut owned = FfiMaterialTextureSet::default();
    for (kind, textures) in baked.materials {
        let Ok(texture) = ffi_material_texture(&textures) else {
            return 0;
        };
        match kind {
            IslandMaterialKind::Dirt => owned.dirt = Some(texture),
            IslandMaterialKind::ForestFloor => owned.forest_floor = Some(texture),
            IslandMaterialKind::Rock => owned.rock = Some(texture),
            IslandMaterialKind::RiverBed => owned.river_bed = Some(texture),
            IslandMaterialKind::Beach => owned.beach = Some(texture),
            IslandMaterialKind::FallenStones => owned.fallen_stones = Some(texture),
            IslandMaterialKind::TreeBark => owned.tree_bark = Some(texture),
            IslandMaterialKind::Road => owned.road = Some(texture),
        }
    }

    let boxed = Box::new(owned);
    let exported = ExportMaterialTextureSet {
        handle: ptr::null_mut(),
        dirt: export_material_texture(boxed.dirt.as_ref()),
        forestFloor: export_material_texture(boxed.forest_floor.as_ref()),
        rock: export_material_texture(boxed.rock.as_ref()),
        riverBed: export_material_texture(boxed.river_bed.as_ref()),
        beach: export_material_texture(boxed.beach.as_ref()),
        fallenStones: export_material_texture(boxed.fallen_stones.as_ref()),
        treeBark: export_material_texture(boxed.tree_bark.as_ref()),
    };
    let handle = Box::into_raw(boxed).cast();
    // SAFETY: output is non-null and writable by contract.
    unsafe {
        *output = ExportMaterialTextureSet { handle, ..exported };
    }
    1
}

/// Borrows the road texture from a bake that selected material bit 0x80.
/// The exported buffers live until the material texture set is released.
///
/// # Safety
/// A non-null handle must come from a live material texture set. A non-null
/// output must point to writable storage for one `ExportMaterialTexture`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn GetMotuRoadMaterialTexture(
    handle: *const c_void,
    output: *mut ExportMaterialTexture,
) -> u8 {
    if output.is_null() {
        return 0;
    }
    let road = unsafe { handle.cast::<FfiMaterialTextureSet>().as_ref() }
        .and_then(|textures| textures.road.as_ref());
    unsafe { output.write(export_material_texture(road)) };
    u8::from(road.is_some())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ReleaseMaterialTextureSet(output: *mut ExportMaterialTextureSet) {
    if output.is_null() {
        return;
    }
    // SAFETY: output is non-null and points to the C result struct.
    let handle = unsafe { (*output).handle };
    if !handle.is_null() {
        // SAFETY: the handle was returned by BakeMotuMaterialTextures and is
        // released exactly once through this function.
        drop(unsafe { Box::from_raw(handle.cast::<FfiMaterialTextureSet>()) });
    }
    // SAFETY: output remains writable for the duration of this call.
    unsafe { *output = ExportMaterialTextureSet::default() };
}

fn ffi_material_texture(textures: &TextureSet) -> Result<FfiMaterialTexture, ()> {
    let width = i32::try_from(textures.dimensions.width).map_err(|_| ())?;
    let height = i32::try_from(textures.dimensions.height).map_err(|_| ())?;
    let minimum_height = textures.metadata.minimum_height_m;
    let maximum_height = textures.metadata.maximum_height_m;
    let base_height = textures.metadata.base_height_m;
    let [physical_tile_width_metres, physical_tile_height_metres] =
        textures.metadata.physical_tile_size_m;
    if !physical_tile_width_metres.is_finite()
        || physical_tile_width_metres <= 0.0
        || !physical_tile_height_metres.is_finite()
        || physical_tile_height_metres <= 0.0
        || !minimum_height.is_finite()
        || !maximum_height.is_finite()
        || !base_height.is_finite()
        || maximum_height <= minimum_height
        || base_height < minimum_height
        || base_height > maximum_height
    {
        return Err(());
    }
    let albedo_rgb = textures
        .albedo
        .pixels()
        .iter()
        .flat_map(|pixel| *pixel)
        .collect::<Vec<_>>();
    let normal_rgb = textures
        .normal
        .pixels()
        .iter()
        .flat_map(|pixel| *pixel)
        .collect::<Vec<_>>();
    let height_r16 = textures
        .height
        .pixels()
        .iter()
        .flat_map(|pixel| pixel.to_le_bytes())
        .collect::<Vec<_>>();
    let occlusion = textures.occlusion.pixels().to_vec();
    for length in [
        albedo_rgb.len(),
        normal_rgb.len(),
        height_r16.len(),
        occlusion.len(),
    ] {
        i32::try_from(length).map_err(|_| ())?;
    }
    Ok(FfiMaterialTexture {
        width,
        height,
        physical_tile_width_metres,
        physical_tile_height_metres,
        minimum_height,
        maximum_height,
        base_height,
        albedo_rgb,
        normal_rgb,
        height_r16,
        occlusion,
    })
}

fn export_material_texture(texture: Option<&FfiMaterialTexture>) -> ExportMaterialTexture {
    let Some(texture) = texture else {
        return ExportMaterialTexture::default();
    };
    ExportMaterialTexture {
        width: texture.width,
        height: texture.height,
        physicalTileWidthMetres: texture.physical_tile_width_metres,
        physicalTileHeightMetres: texture.physical_tile_height_metres,
        minimumHeight: texture.minimum_height,
        maximumHeight: texture.maximum_height,
        baseHeight: texture.base_height,
        albedoRgb: export_bytes(&texture.albedo_rgb),
        normalRgb: export_bytes(&texture.normal_rgb),
        heightR16: export_bytes(&texture.height_r16),
        occlusion: export_bytes(&texture.occlusion),
    }
}

fn export_bytes(bytes: &[u8]) -> ByteExportArray {
    ByteExportArray {
        data: bytes.as_ptr(),
        length: i32::try_from(bytes.len()).expect("FFI material byte lengths were checked"),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateProceduralTree(
    seed: i32,
    lod0_wood_output: *mut ExportMesh,
    lod0_foliage_output: *mut ExportMesh,
    lod1_wood_output: *mut ExportMesh,
    lod1_foliage_output: *mut ExportMesh,
) {
    let outputs = [
        lod0_wood_output,
        lod0_foliage_output,
        lod1_wood_output,
        lod1_foliage_output,
    ];
    if outputs.iter().any(|output| output.is_null())
        || outputs
            .iter()
            .enumerate()
            .any(|(index, output)| outputs[index + 1..].contains(output))
    {
        return;
    }
    // SAFETY: all pointers are non-null, distinct, and promised writable by
    // the caller. Defaults make every early observation safely releasable.
    for output in outputs {
        unsafe { output.write(ExportMesh::default()) };
    }
    let mut tree = generate_tree(u64::from(seed.cast_unsigned()));
    let lod0_wood_material = procedural_tree_root_material(&tree.lod0_wood);
    let lod1_wood_material = procedural_tree_root_material(&tree.lod1_wood);
    let lod0_foliage_material = procedural_tree_root_material(&tree.lod0_foliage);
    let lod1_foliage_material = procedural_tree_root_material(&tree.lod1_foliage);
    encode_foliage_ground_distances(&mut tree.lod0_foliage, 0.0);
    encode_foliage_ground_distances(&mut tree.lod1_foliage, 0.0);
    let lod0_wood = export_mesh(tree.lod0_wood, lod0_wood_material, Vec::new());
    let lod0_foliage = export_mesh(tree.lod0_foliage, lod0_foliage_material, Vec::new());
    let lod1_wood = export_mesh(tree.lod1_wood, lod1_wood_material, Vec::new());
    let lod1_foliage = export_mesh(tree.lod1_foliage, lod1_foliage_material, Vec::new());
    // SAFETY: output ownership transfers to the caller and each independent
    // handle must subsequently be passed to ReleaseMesh exactly once.
    unsafe {
        lod0_wood_output.write(lod0_wood);
        lod0_foliage_output.write(lod0_foliage);
        lod1_wood_output.write(lod1_wood);
        lod1_foliage_output.write(lod1_foliage);
    }
}

/// Exports the whole LOD3 silhouette. Release with `ReleaseMesh` like other mesh exports.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateIslandLod3Mesh(handle: *const c_void, output: *mut ExportMesh) {
    let Some(island) = (unsafe { island_ref(handle) }) else {
        return;
    };
    let Some(output) = (unsafe { output.as_mut() }) else {
        return;
    };
    *output = export_mesh(island.horizon_mesh(), Vec::new(), Vec::new());
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateMesh(
    handle: *const c_void,
    area: *const ExportArea,
    lod: i32,
    clamp_sides: u8,
    output: *mut ExportMesh,
) {
    let Some(island) = (unsafe { island_ref(handle) }) else {
        return;
    };
    let Some(output) = (unsafe { output.as_mut() }) else {
        return;
    };
    let bounds = if area.is_null() {
        BoundingBox::default()
    } else {
        // SAFETY: non-null area must point to a readable ExportArea.
        unsafe { (*area).into() }
    };
    let lod = usize::try_from(lod.max(0)).unwrap_or(0);
    let Some(sliced) = island.render_mesh_in(lod, bounds, clamp_sides) else {
        return;
    };
    let material = island.surface_weights_for(&sliced);
    let environment = island.environment_values_for(&sliced);
    *output = export_mesh(sliced, material, environment);
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateSkyDome(output: *mut ExportMesh) {
    let Some(output) = (unsafe { output.as_mut() }) else {
        return;
    };
    *output = export_mesh(generate_sky_dome(), Vec::new(), Vec::new());
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateCloudWeatherMap(
    seed: i32,
    resolution: i32,
    output: *mut ExportCloudWeatherMap,
) -> u8 {
    let Some(output) = (unsafe { output.as_mut() }) else {
        return 0;
    };
    *output = ExportCloudWeatherMap::default();
    let Ok(resolution) = u32::try_from(resolution) else {
        return 0;
    };
    let seed = u64::from(seed.cast_unsigned());
    let Ok(map) = generate_cloud_weather_map(seed, resolution) else {
        return 0;
    };
    *output = export_cloud_weather_map(Box::new(map));
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ReleaseCloudWeatherMap(output: *mut ExportCloudWeatherMap) {
    let Some(output) = (unsafe { output.as_mut() }) else {
        return;
    };
    if !output.handle.is_null() {
        // SAFETY: handle came from CreateCloudWeatherMap and is released once.
        drop(unsafe { Box::from_raw(output.handle.cast::<CloudWeatherMap>()) });
    }
    *output = ExportCloudWeatherMap::default();
}

/// Exports the authoritative XY-safe surface for collision and downward
/// queries. This never returns render-only folds or overhangs.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateSupportMesh(
    handle: *const c_void,
    area: *const ExportArea,
    lod: i32,
    output: *mut ExportMesh,
) {
    let Some(island) = (unsafe { island_ref(handle) }) else {
        return;
    };
    let Some(output) = (unsafe { output.as_mut() }) else {
        return;
    };
    let bounds = if area.is_null() {
        BoundingBox::default()
    } else {
        // SAFETY: non-null area must point to a readable ExportArea.
        unsafe { (*area).into() }
    };
    let lod = usize::try_from(lod.max(0)).unwrap_or(0);
    let Some(mesh) = island.mesh_in(lod, bounds) else {
        return;
    };
    let material = island.surface_weights_for(&mesh);
    let environment = island.environment_values_for(&mesh);
    *output = export_mesh(mesh, material, environment);
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateMeshGrid(
    handle: *const c_void,
    area: *const ExportArea,
    lod: i32,
    divisions: i32,
    clamp_sides: u8,
    output: *mut ExportMeshGrid,
) {
    let Some(island) = (unsafe { island_ref(handle) }) else {
        return;
    };
    let Some(output) = (unsafe { output.as_mut() }) else {
        return;
    };
    let lod = usize::try_from(lod.max(0)).unwrap_or(0);
    let bounds = if area.is_null() {
        BoundingBox::default()
    } else {
        // SAFETY: non-null area must point to a readable ExportArea.
        unsafe { (*area).into() }
    };
    let divisions = usize::try_from(divisions.max(0)).unwrap_or(0);
    let Some(tiles) = island.render_mesh_grid(lod, bounds, divisions, clamp_sides) else {
        return;
    };
    *output = export_mesh_grid(
        tiles,
        |tile| island.surface_weights_for(tile),
        |tile| island.environment_values_for(tile),
    );
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ReleaseMeshGrid(output: *mut ExportMeshGrid) {
    let Some(output) = (unsafe { output.as_mut() }) else {
        return;
    };
    if !output.handle.is_null() {
        // SAFETY: handle came from CreateMeshGrid and is released once.
        let mut meshes = unsafe { Box::from_raw(output.handle.cast::<Vec<ExportMesh>>()) };
        for mesh in meshes.iter_mut() {
            // SAFETY: each mesh follows ExportMesh ownership rules.
            unsafe { ReleaseMesh(mesh) };
        }
    }
    *output = ExportMeshGrid::default();
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ReleaseMesh(output: *mut ExportMesh) {
    let Some(output) = (unsafe { output.as_mut() }) else {
        return;
    };
    if !output.handle.is_null() {
        // SAFETY: handle came from export_mesh and is released once.
        drop(unsafe { Box::from_raw(output.handle.cast::<ExportedMesh>()) });
        *output = ExportMesh::default();
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateRiverMesh(
    handle: *const c_void,
    area: *const ExportArea,
    output: *mut ExportMeshWithUv,
) {
    let Some(island) = (unsafe { island_ref(handle) }) else {
        return;
    };
    let Some(output) = (unsafe { output.as_mut() }) else {
        return;
    };
    let bounds = if area.is_null() {
        BoundingBox::default()
    } else {
        // SAFETY: non-null area must point to a readable ExportArea.
        unsafe { (*area).into() }
    };
    let water = island.river_mesh();
    let mesh = if bounds == BoundingBox::default() {
        water.clone()
    } else {
        slice_river_mesh_grid(water, bounds, 1)
            .pop()
            .unwrap_or_default()
    };
    let uv_data = mesh.uv.as_ptr();
    let uv_length = length_i32(mesh.uv.len());
    let base = export_mesh(mesh, Vec::new(), Vec::new());
    *output = ExportMeshWithUv {
        handle: base.handle,
        vertices: base.vertices,
        normals: base.normals,
        triangles: base.triangles,
        uv: Vector2ExportArray {
            data: uv_data,
            length: uv_length,
        },
        material: base.material,
        environment: base.environment,
    };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateRiverMeshGrid(
    handle: *const c_void,
    area: *const ExportArea,
    divisions: i32,
    output: *mut ExportMeshGrid,
) {
    let Some(island) = (unsafe { island_ref(handle) }) else {
        return;
    };
    let Some(output) = (unsafe { output.as_mut() }) else {
        return;
    };
    let bounds = if area.is_null() {
        BoundingBox::default()
    } else {
        // SAFETY: non-null area must point to a readable ExportArea.
        unsafe { (*area).into() }
    };
    let divisions = usize::try_from(divisions.max(0)).unwrap_or(0);
    *output = export_mesh_grid(
        slice_river_mesh_grid(island.river_mesh(), bounds, divisions),
        |_| Vec::new(),
        |_| Vec::new(),
    );
}

fn slice_river_mesh_grid(mesh: &Mesh, bounds: BoundingBox, divisions: usize) -> Vec<Mesh> {
    // Standing water uses negative U for its planar chart. Keep that chart
    // separate where the lake and flowing channel share an outlet vertex.
    if mesh.uv.iter().any(|uv| uv.x < -0.5) {
        mesh.sliced_grid_preserving_uv_seams(bounds, divisions)
    } else {
        mesh.sliced_grid(bounds, divisions)
    }
}

/// Exports whole-tree owner tiles for the requested visual wood LOD.
///
/// Visual LOD mapping is owned by `Island`: LOD0 and LOD1 select their detailed
/// combined streams while LOD2 selects the central-trunk-only stream. Every
/// successful call publishes exactly `divisions * divisions` releasable mesh
/// entries.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateForestWoodMeshGrid(
    handle: *const c_void,
    area: *const ExportArea,
    visual_lod: i32,
    divisions: i32,
    output: *mut ExportMeshGrid,
) {
    let Some(output) = (unsafe { output.as_mut() }) else {
        return;
    };
    *output = ExportMeshGrid::default();
    let Some(island) = (unsafe { island_ref(handle) }) else {
        return;
    };
    let Some((bounds, visual_lod, divisions, tile_count)) =
        forest_grid_arguments(area, visual_lod, divisions)
    else {
        return;
    };
    let Some(tiles) = island.forest_mesh_grid(ForestMeshKind::Wood, visual_lod, bounds, divisions)
    else {
        return;
    };
    let Some(export) = export_forest_mesh_grid(tiles, tile_count) else {
        return;
    };
    *output = export;
}

/// Exports whole-cluster owner tiles for the requested visual foliage LOD.
///
/// Visual LOD2 and LOD1 intentionally share the low-poly foliage stream. The
/// island accessor performs that mapping and returns a fixed owner grid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateForestFoliageMeshGrid(
    handle: *const c_void,
    area: *const ExportArea,
    visual_lod: i32,
    divisions: i32,
    output: *mut ExportMeshGrid,
) {
    let Some(output) = (unsafe { output.as_mut() }) else {
        return;
    };
    *output = ExportMeshGrid::default();
    let Some(island) = (unsafe { island_ref(handle) }) else {
        return;
    };
    let Some((bounds, visual_lod, divisions, tile_count)) =
        forest_grid_arguments(area, visual_lod, divisions)
    else {
        return;
    };
    let Some(tiles) =
        island.forest_mesh_grid(ForestMeshKind::Foliage, visual_lod, bounds, divisions)
    else {
        return;
    };
    let Some(export) = export_forest_mesh_grid(tiles, tile_count) else {
        return;
    };
    *output = export;
}

/// Exports the fixed 64x64 LOD0 owner grid of complete reed/rush clumps.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateReedMeshGrid(handle: *const c_void, output: *mut ExportMeshGrid) {
    let Some(output) = (unsafe { output.as_mut() }) else {
        return;
    };
    *output = ExportMeshGrid::default();
    let Some(island) = (unsafe { island_ref(handle) }) else {
        return;
    };
    let tiles = island.reed_mesh_tiles().to_vec();
    if tiles.len() != REED_TILE_RESOLUTION * REED_TILE_RESOLUTION {
        return;
    }
    *output = export_reed_mesh_grid(tiles);
}

/// Exports the fixed 64x64 LOD0 owner grid of complete fern rosettes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateFernMeshGrid(handle: *const c_void, output: *mut ExportMeshGrid) {
    let Some(output) = (unsafe { output.as_mut() }) else {
        return;
    };
    *output = ExportMeshGrid::default();
    let Some(island) = (unsafe { island_ref(handle) }) else {
        return;
    };
    let tiles = island.fern_mesh_tiles().to_vec();
    if tiles.len() != FERN_TILE_RESOLUTION * FERN_TILE_RESOLUTION {
        return;
    }
    *output = export_fern_mesh_grid(tiles);
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateRiverRockMeshGrid(
    handle: *const c_void,
    area: *const ExportArea,
    divisions: i32,
    output: *mut ExportMeshGrid,
) {
    let Some(island) = (unsafe { island_ref(handle) }) else {
        return;
    };
    let Some(output) = (unsafe { output.as_mut() }) else {
        return;
    };
    let bounds = if area.is_null() {
        BoundingBox::default()
    } else {
        // SAFETY: non-null area must point to a readable ExportArea.
        unsafe { (*area).into() }
    };
    let divisions = usize::try_from(divisions.max(0)).unwrap_or(0);
    *output = export_mesh_grid(
        island.river_rock_mesh().sliced_grid(bounds, divisions),
        |_| Vec::new(),
        |_| Vec::new(),
    );
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateWaterfallFeet(
    handle: *const c_void,
    output: *mut ExportWaterfallFeet,
) {
    let Some(island) = (unsafe { island_ref(handle) }) else {
        return;
    };
    let Some(output) = (unsafe { output.as_mut() }) else {
        return;
    };
    let feet: Vec<WaterfallFootExport> = island
        .waterfall_feet()
        .iter()
        .map(|foot| WaterfallFootExport {
            position: foot.position,
            direction: foot.direction,
            half_width: foot.half_width,
            drop: foot.drop,
        })
        .collect();
    let owner = Box::new(feet);
    let export = ExportWaterfallFeet {
        handle: ptr::null_mut(),
        data: owner.as_ptr(),
        length: length_i32(owner.len()),
    };
    *output = ExportWaterfallFeet {
        handle: Box::into_raw(owner).cast(),
        ..export
    };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ReleaseWaterfallFeet(output: *mut ExportWaterfallFeet) {
    let Some(output) = (unsafe { output.as_mut() }) else {
        return;
    };
    if !output.handle.is_null() {
        // SAFETY: handle came from CreateWaterfallFeet and is released once.
        drop(unsafe { Box::from_raw(output.handle.cast::<Vec<WaterfallFootExport>>()) });
    }
    *output = ExportWaterfallFeet::default();
}

/// Owned sparse wildlife anchors in normalized Rust XYZ (Z up).
#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct ExportLandBirdPerches {
    pub handle: *mut c_void,
    pub data: *const crate::terrain::LandBirdPerch,
    pub length: i32,
}
const _: () = assert!(size_of::<crate::terrain::LandBirdPerch>() == 24);

#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateLandBirdPerches(
    handle: *const c_void,
    divisions: u32,
    output: *mut ExportLandBirdPerches,
) {
    let Some(output) = (unsafe { output.as_mut() }) else {
        return;
    };
    *output = ExportLandBirdPerches::default();
    let Some(island) = (unsafe { island_ref(handle) }) else {
        return;
    };
    if divisions == 0 || divisions > 256 {
        return;
    }
    let owner = Box::new(island.land_bird_perches(divisions));
    output.data = owner.as_ptr();
    output.length = length_i32(owner.len());
    output.handle = Box::into_raw(owner).cast();
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ReleaseLandBirdPerches(output: *mut ExportLandBirdPerches) {
    let Some(output) = (unsafe { output.as_mut() }) else {
        return;
    };
    if !output.handle.is_null() {
        // SAFETY: this handle came from CreateLandBirdPerches and is released once.
        drop(unsafe { Box::from_raw(output.handle.cast::<Vec<crate::terrain::LandBirdPerch>>()) });
    }
    *output = ExportLandBirdPerches::default();
}

/// Exports one compact capsule description for every placed central trunk.
///
/// Positions and radii use normalized island coordinates. The returned owner
/// must be released exactly once with `ReleaseForestTrunkColliders`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateForestTrunkColliders(
    handle: *const c_void,
    output: *mut ExportForestTrunkColliders,
) {
    let Some(output) = (unsafe { output.as_mut() }) else {
        return;
    };
    *output = ExportForestTrunkColliders::default();
    let Some(island) = (unsafe { island_ref(handle) }) else {
        return;
    };
    let Ok(colliders) = island
        .forest_meshes()
        .trunk_colliders()
        .map(|collider| collider.map(ForestTrunkColliderExport::from))
        .collect::<Result<Vec<_>, _>>()
    else {
        return;
    };
    let owner = Box::new(colliders);
    let export = ExportForestTrunkColliders {
        handle: ptr::null_mut(),
        data: owner.as_ptr(),
        length: length_i32(owner.len()),
    };
    *output = ExportForestTrunkColliders {
        handle: Box::into_raw(owner).cast(),
        ..export
    };
}

/// Exports oriented log-box axes and half widths, using the trunk export layout.
/// Release with `ReleaseForestTrunkColliders`; positions are normalized island coordinates.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateForestLogColliders(
    handle: *const c_void,
    output: *mut ExportForestTrunkColliders,
) {
    let Some(output) = (unsafe { output.as_mut() }) else {
        return;
    };
    *output = ExportForestTrunkColliders::default();
    let Some(island) = (unsafe { island_ref(handle) }) else {
        return;
    };
    let owner = Box::new(
        island
            .forest_meshes()
            .logs
            .iter()
            .map(|log| ForestTrunkColliderExport::from(log.collider()))
            .collect::<Vec<_>>(),
    );
    output.data = owner.as_ptr();
    output.length = length_i32(owner.len());
    output.handle = Box::into_raw(owner).cast();
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ReleaseForestTrunkColliders(output: *mut ExportForestTrunkColliders) {
    let Some(output) = (unsafe { output.as_mut() }) else {
        return;
    };
    if !output.handle.is_null() {
        // SAFETY: handle came from CreateForestTrunkColliders and is released once.
        drop(unsafe { Box::from_raw(output.handle.cast::<Vec<ForestTrunkColliderExport>>()) });
    }
    *output = ExportForestTrunkColliders::default();
}

/// Exports normalized XYZ centres and W radii of rendered large boulders.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateBoulderColliders(
    handle: *const c_void,
    output: *mut ExportBoulderColliders,
) {
    let Some(output) = (unsafe { output.as_mut() }) else {
        return;
    };
    *output = ExportBoulderColliders::default();
    let Some(island) = (unsafe { island_ref(handle) }) else {
        return;
    };
    // An owned copy lets the caller release the island independently of this export.
    let owner = Box::new(island.decorations().boulders.clone());
    output.data = owner.as_ptr();
    output.length = length_i32(owner.len());
    output.handle = Box::into_raw(owner).cast();
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ReleaseBoulderColliders(output: *mut ExportBoulderColliders) {
    let Some(output) = (unsafe { output.as_mut() }) else {
        return;
    };
    if !output.handle.is_null() {
        // SAFETY: this handle came from CreateBoulderColliders and is released once.
        drop(unsafe { Box::from_raw(output.handle.cast::<Vec<Vec4>>()) });
    }
    *output = ExportBoulderColliders::default();
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ReleaseMeshWithUV(output: *mut ExportMeshWithUv) {
    let Some(output) = (unsafe { output.as_mut() }) else {
        return;
    };
    let mut base = ExportMesh {
        handle: output.handle,
        vertices: output.vertices,
        normals: output.normals,
        triangles: output.triangles,
        uv: output.uv,
        material: output.material,
        environment: output.environment,
    };
    // SAFETY: base owns the same mesh handle.
    unsafe { ReleaseMesh(&raw mut base) };
    *output = ExportMeshWithUv::default();
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn GetDecoration(handle: *const c_void, output: *mut ExportDecoration) {
    let Some(island) = (unsafe { island_ref(handle) }) else {
        return;
    };
    let Some(output) = (unsafe { output.as_mut() }) else {
        return;
    };
    let decorations = island.decorations();
    *output = ExportDecoration {
        trees: Vector3ExportArray {
            data: decorations.trees().as_ptr(),
            length: length_i32(decorations.trees().len()),
        },
        bushes: Vector3ExportArray {
            data: decorations.bushes().as_ptr(),
            length: length_i32(decorations.bushes().len()),
        },
    };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateTreeBillboards(
    handle: *const c_void,
    input: *const TreeMeshPrototypes,
    output: *mut ExportTreeBillboardsArray,
) {
    let Some(island) = (unsafe { island_ref(handle) }) else {
        return;
    };
    let Some(input) = (unsafe { input.as_ref() }) else {
        return;
    };
    let Some(output) = (unsafe { output.as_mut() }) else {
        return;
    };
    if input.prototypes.is_null() || input.length <= 0 {
        return;
    }
    let length = usize::try_from(input.length).unwrap_or(0);
    // SAFETY: input promises a readable prototype array of the given length.
    let prototypes = unsafe { std::slice::from_raw_parts(input.prototypes, length) };
    let trees = island.decorations().trees();
    let mut offsets: [Vec<i32>; 8] = std::array::from_fn(|_| Vec::with_capacity(length));

    for (octant, offset_list) in offsets.iter_mut().enumerate() {
        let angle = f32::from(u8::try_from(octant).unwrap_or(0)) * std::f32::consts::TAU / 8.0;
        let side = Vec2::new(angle.cos(), angle.sin());
        let facing = Vec3::new(-side.y, side.x, 0.0);
        let mut mesh = Mesh::default();
        for (prototype_index, prototype) in prototypes.iter().enumerate() {
            let Ok(tree_index) = usize::try_from(prototype.offset) else {
                continue;
            };
            let Some(&tree) = trees.get(tree_index) else {
                continue;
            };
            let scale = prototype.scale.max(0.000_001);
            let half_width = scale * 0.5;
            let height = scale * 2.0;
            let base = u32::try_from(mesh.vertices.len()).unwrap_or(u32::MAX);
            mesh.vertices.extend([
                Vec3::new(
                    tree.x - side.x * half_width,
                    tree.y - side.y * half_width,
                    tree.z,
                ),
                Vec3::new(
                    tree.x + side.x * half_width,
                    tree.y + side.y * half_width,
                    tree.z,
                ),
                Vec3::new(
                    tree.x - side.x * half_width,
                    tree.y - side.y * half_width,
                    tree.z + height,
                ),
                Vec3::new(
                    tree.x + side.x * half_width,
                    tree.y + side.y * half_width,
                    tree.z + height,
                ),
            ]);
            mesh.normals.extend([facing; 4]);
            mesh.uv.extend([
                Vec2::new(0.0, 0.0),
                Vec2::new(1.0, 0.0),
                Vec2::new(0.0, 1.0),
                Vec2::new(1.0, 1.0),
            ]);
            mesh.triangles
                .extend([base, base + 2, base + 1, base + 1, base + 2, base + 3]);
            offset_list.push(i32::try_from(prototype_index).unwrap_or(i32::MAX));
        }
        output.octants[octant].mesh = export_mesh(mesh, Vec::new(), Vec::new());
        output.octants[octant].offsets = offset_list.as_mut_ptr();
    }
    output.offsetsHandle = Box::into_raw(Box::new(BillboardOffsets(offsets))).cast();
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ReleaseTreeBillboards(output: *mut ExportTreeBillboardsArray) {
    let Some(output) = (unsafe { output.as_mut() }) else {
        return;
    };
    for octant in &mut output.octants {
        // SAFETY: each mesh was allocated by CreateTreeBillboards.
        unsafe { ReleaseMesh(&raw mut octant.mesh) };
        octant.offsets = ptr::null_mut();
    }
    if !output.offsetsHandle.is_null() {
        // SAFETY: handle came from CreateTreeBillboards and is released once.
        let offsets = unsafe { Box::from_raw(output.offsetsHandle.cast::<BillboardOffsets>()) };
        let _ = offsets.0.iter().map(Vec::len).sum::<usize>();
        drop(offsets);
    }
    *output = ExportTreeBillboardsArray::default();
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateHeightMap(
    handle: *const c_void,
    resolution: i32,
) -> *mut ExportHeightMapWithSeaLevel {
    let Some(island) = (unsafe { island_ref(handle) }) else {
        return ptr::null_mut();
    };
    let resolution = resolution.max(1);
    let dimension = u32::try_from(resolution).unwrap_or(1);
    let data = island.height_map(dimension, dimension);
    Box::into_raw(Box::new(ExportHeightMapWithSeaLevel {
        width: resolution,
        height: resolution,
        data: leak_buffer(&data),
        seaLevel: 0.0,
    }))
}

/// Samples the final LOD 0 terrain on one global lattice whose overlapping
/// rows and columns are shared by all 64x64 Unity terrain-collider tiles.
///
/// `samples_per_tile` must be 33, 65, or 129. The returned map owns its data
/// and must be released exactly once with `ReleaseTerrainColliderHeightMap`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateTerrainColliderHeightMap(
    handle: *const c_void,
    samples_per_tile: i32,
) -> *mut ExportHeightMapWithSeaLevel {
    let Some(island) = (unsafe { island_ref(handle) }) else {
        return ptr::null_mut();
    };
    let Some(dimension) = terrain_collider_heightmap_dimension(samples_per_tile) else {
        return ptr::null_mut();
    };
    let Ok(dimension_u32) = u32::try_from(dimension) else {
        return ptr::null_mut();
    };
    let data = island.height_map(dimension_u32, dimension_u32);
    Box::into_raw(Box::new(ExportHeightMapWithSeaLevel {
        width: dimension,
        height: dimension,
        data: leak_buffer(&data),
        seaLevel: 0.0,
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ReleaseHeightMap(map: *mut ExportHeightMapWithSeaLevel) {
    if map.is_null() {
        return;
    }
    // SAFETY: map came from CreateHeightMap and is released once.
    let map = unsafe { Box::from_raw(map) };
    // SAFETY: data came from leak_buffer and is released once.
    unsafe { release_buffer(map.data) };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ReleaseTerrainColliderHeightMap(map: *mut ExportHeightMapWithSeaLevel) {
    // SAFETY: both height-map constructors use the same owned representation.
    unsafe { ReleaseHeightMap(map) };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateNormalMap(
    handle: *const c_void,
    lod: i32,
    dimension: i32,
) -> *mut u8 {
    let Some(island) = (unsafe { island_ref(handle) }) else {
        return ptr::null_mut();
    };
    let dimension = u32::try_from(dimension.max(1)).unwrap_or(1);
    let Ok(lod) = usize::try_from(lod) else {
        return ptr::null_mut();
    };
    island
        .surface_maps(lod, dimension, dimension)
        .map_or(ptr::null_mut(), |maps| leak_buffer(maps.normal_rgb()))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ReleaseNormalMap(data: *mut u8) {
    // SAFETY: data came from CreateNormalMap and is released once.
    unsafe { release_buffer(data) };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateSurfaceMaps(
    handle: *const c_void,
    lod: i32,
    dimension: i32,
    output: *mut ExportSurfaceMaps,
) {
    let Some(output) = (unsafe { output.as_mut() }) else {
        return;
    };
    *output = ExportSurfaceMaps::default();
    let Some(island) = (unsafe { island_ref(handle) }) else {
        return;
    };
    let Ok(lod) = usize::try_from(lod) else {
        return;
    };
    let dimension = u32::try_from(dimension.max(1)).unwrap_or(1);
    let Some(maps) = island.surface_maps(lod, dimension, dimension) else {
        return;
    };
    *output = export_surface_maps(Box::new(maps));
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ReleaseSurfaceMaps(output: *mut ExportSurfaceMaps) {
    let Some(output) = (unsafe { output.as_mut() }) else {
        return;
    };
    if !output.handle.is_null() {
        // SAFETY: handle came from CreateSurfaceMaps and is released once.
        drop(unsafe { Box::from_raw(output.handle.cast::<SurfaceMaps>()) });
    }
    *output = ExportSurfaceMaps::default();
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateSeaMask(
    handle: *const c_void,
    dimension: i32,
    output: *mut ExportSeaMask,
) {
    let Some(output) = (unsafe { output.as_mut() }) else {
        return;
    };
    *output = ExportSeaMask::default();
    let Some(island) = (unsafe { island_ref(handle) }) else {
        return;
    };
    let dimension = u32::try_from(dimension.max(1)).unwrap_or(1);
    let Some(mask) = island.sea_mask(dimension, dimension) else {
        return;
    };
    *output = export_sea_mask(Box::new(mask));
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ReleaseSeaMask(output: *mut ExportSeaMask) {
    let Some(output) = (unsafe { output.as_mut() }) else {
        return;
    };
    if !output.handle.is_null() {
        // SAFETY: handle came from CreateSeaMask and is released once.
        drop(unsafe { Box::from_raw(output.handle.cast::<SeaMask>()) });
    }
    *output = ExportSeaMask::default();
}

#[unsafe(no_mangle)]
pub extern "C" fn CreateNormalMap3DC(
    _handle: *const c_void,
    _lod: i32,
    _dimension: i32,
) -> *mut u8 {
    ptr::null_mut()
}

#[unsafe(no_mangle)]
pub extern "C" fn ReleaseNormalMap3DC(_data: *mut u8) {}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ExportFoliageData(handle: *const c_void, dimension: i32) -> *mut u32 {
    let Some(island) = (unsafe { island_ref(handle) }) else {
        return ptr::null_mut();
    };
    leak_buffer(&island.foliage_map(u32::try_from(dimension.max(1)).unwrap_or(1)))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ReleaseFoliageData(data: *mut u32) {
    // SAFETY: data came from ExportFoliageData and is released once.
    unsafe { release_buffer(data) };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateSeaDepthMap(handle: *const c_void, dimension: i32) -> *mut f32 {
    let Some(island) = (unsafe { island_ref(handle) }) else {
        return ptr::null_mut();
    };
    let dimension = u32::try_from(dimension.max(1)).unwrap_or(1);
    leak_buffer(&island.sea_depth_map(dimension, dimension))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ReleaseSeaDepthMap(data: *mut f32) {
    // SAFETY: data came from CreateSeaDepthMap and is released once.
    unsafe { release_buffer(data) };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn SaveMotu(handle: *const c_void, path: *const c_char) {
    let _ = unsafe { SaveMotuSnapshot(handle, path) };
}

/// Saves a complete generated-island snapshot directly to `path`.
///
/// Returns zero on success, one for an invalid argument, two when the path is
/// missing, three for corrupt/unsupported data, and four for another I/O error.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SaveMotuSnapshot(handle: *const c_void, path: *const c_char) -> i32 {
    let Some(island) = (unsafe { island_ref(handle) }) else {
        return 1;
    };
    let Some(path) = (unsafe { path_from_c(path) }) else {
        return 1;
    };
    island
        .save(path)
        .map_or_else(|error| snapshot_error_status(&error), |()| 0)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn LoadMotu(path: *const c_char) -> *mut c_void {
    unsafe { LoadMotuSnapshot(path, ptr::null_mut()) }
}

/// Loads a generated snapshot, returning ownership of a normal island handle.
/// `status` receives the same status codes as `SaveMotuSnapshot` when non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn LoadMotuSnapshot(path: *const c_char, status: *mut i32) -> *mut c_void {
    if let Some(status) = unsafe { status.as_mut() } {
        *status = 1;
    }
    let Some(path) = (unsafe { path_from_c(path) }) else {
        return ptr::null_mut();
    };
    match Island::load(path) {
        Ok(island) => {
            if let Some(status) = unsafe { status.as_mut() } {
                *status = 0;
            }
            Box::into_raw(Box::new(island)).cast()
        }
        Err(error) => {
            if let Some(status) = unsafe { status.as_mut() } {
                *status = snapshot_error_status(&error);
            }
            ptr::null_mut()
        }
    }
}

fn snapshot_error_status(error: &io::Error) -> i32 {
    match error.kind() {
        io::ErrorKind::NotFound => 2,
        io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof => 3,
        _ => 4,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ReleaseMeshes(output: *mut ExportMeshArray) {
    let Some(output) = (unsafe { output.as_mut() }) else {
        return;
    };
    if output.data.is_null() || output.length <= 0 {
        return;
    }
    // SAFETY: data is an array of length elements supplied by the ABI caller.
    let length = usize::try_from(output.length).unwrap_or(0);
    let meshes = unsafe { std::slice::from_raw_parts_mut(output.data, length) };
    for mesh in meshes {
        // SAFETY: each element follows ExportMesh ownership rules.
        unsafe { ReleaseMesh(mesh) };
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn SetLogFile(_path: *const c_char) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_material_ffi_owns_all_buffers_until_one_release() {
        let inputs = MotuMaterialInputs {
            dirtColour: [0.1, 0.06, 0.03],
            stoneColour: [0.25, 0.27, 0.24],
            sandColour: [0.34, 0.28, 0.09],
        };
        let options = MotuMaterialBakeOptions {
            width: 64,
            height: 64,
            normalConvention: 1,
            materialMask: 0xff,
            reserved: [0; 2],
        };
        let mut output = ExportMaterialTextureSet::default();
        // SAFETY: all inputs and the output remain live through the call, and
        // the returned allocation is released once below.
        let succeeded = unsafe {
            BakeMotuMaterialTextures(&raw const inputs, &raw const options, &raw mut output)
        };
        assert_eq!(succeeded, 1);
        assert!(!output.handle.is_null());
        let mut road = ExportMaterialTexture::default();
        // SAFETY: the returned material set owns the buffers until release.
        assert_eq!(
            unsafe { GetMotuRoadMaterialTexture(output.handle, &raw mut road) },
            1
        );
        let road_recipe: crate::procedural_textures::TextureRecipe =
            serde_json::from_str(include_str!("../texture-recipes/Road.json"))
                .expect("embedded Road recipe");
        assert_eq!(
            (road.physicalTileWidthMetres, road.physicalTileHeightMetres),
            (
                road_recipe.physical_tile_width_m,
                road_recipe.physical_tile_height_m,
            )
        );
        assert_eq!(
            (road.minimumHeight, road.maximumHeight, road.baseHeight),
            (
                road_recipe.displacement.minimum_m,
                road_recipe.displacement.maximum_m,
                road_recipe.displacement.base_m,
            )
        );
        for texture in [
            output.dirt,
            output.forestFloor,
            output.rock,
            output.riverBed,
            output.beach,
            output.fallenStones,
            output.treeBark,
            road,
        ] {
            assert_eq!((texture.width, texture.height), (64, 64));
            assert!(texture.physicalTileWidthMetres > 0.0);
            assert!(texture.physicalTileHeightMetres > 0.0);
            assert!(texture.minimumHeight < texture.maximumHeight);
            assert!(texture.baseHeight >= texture.minimumHeight);
            assert!(texture.baseHeight <= texture.maximumHeight);
            assert_eq!(texture.albedoRgb.length, 64 * 64 * 3);
            assert_eq!(texture.normalRgb.length, 64 * 64 * 3);
            assert_eq!(texture.heightR16.length, 64 * 64 * 2);
            assert_eq!(texture.occlusion.length, 64 * 64);
            assert!(!texture.albedoRgb.data.is_null());
            assert!(!texture.normalRgb.data.is_null());
            assert!(!texture.heightR16.data.is_null());
            assert!(!texture.occlusion.data.is_null());
        }
        assert_eq!(
            (
                output.fallenStones.minimumHeight,
                output.fallenStones.maximumHeight,
                output.fallenStones.baseHeight,
            ),
            (-0.014, 0.032, 0.0),
        );
        assert_eq!(
            (
                output.riverBed.minimumHeight,
                output.riverBed.maximumHeight,
                output.riverBed.baseHeight,
            ),
            (0.0, 0.015, 0.0),
        );
        assert_eq!(
            (
                output.treeBark.physicalTileWidthMetres,
                output.treeBark.physicalTileHeightMetres,
            ),
            (1.2, 1.6),
        );
        // SAFETY: output owns the still-live handle returned above.
        unsafe { ReleaseMaterialTextureSet(&raw mut output) };
        assert!(output.handle.is_null());
        assert!(output.rock.albedoRgb.data.is_null());
    }

    #[test]
    fn runtime_material_ffi_rejects_invalid_requests_without_a_handle() {
        let inputs = MotuMaterialInputs {
            dirtColour: [f32::NAN, 0.06, 0.03],
            stoneColour: [0.25, 0.27, 0.24],
            sandColour: [0.34, 0.28, 0.09],
        };
        let options = MotuMaterialBakeOptions {
            width: 8,
            height: 8,
            normalConvention: 0,
            materialMask: 0x7f,
            reserved: [0; 2],
        };
        let mut output = ExportMaterialTextureSet {
            handle: ptr::dangling_mut(),
            ..ExportMaterialTextureSet::default()
        };
        // SAFETY: readable request values and one writable output are provided.
        let succeeded = unsafe {
            BakeMotuMaterialTextures(&raw const inputs, &raw const options, &raw mut output)
        };
        assert_eq!(succeeded, 0);
        assert!(output.handle.is_null());
    }

    #[test]
    fn forest_grid_invalid_inputs_leave_a_default_export() {
        let invalid_areas = [
            ExportArea {
                min: Vec3::new(f32::NAN, 0.0, f32::MIN),
                max: Vec3::new(1.0, 1.0, f32::MAX),
            },
            ExportArea {
                min: Vec3::new(0.0, 0.0, f32::MIN),
                max: Vec3::new(0.0, 1.0, f32::MAX),
            },
            ExportArea {
                min: Vec3::new(0.0, 0.0, 1.0),
                max: Vec3::new(1.0, 1.0, 0.0),
            },
        ];
        for area in invalid_areas {
            assert!(forest_grid_arguments(&raw const area, 0, 8).is_none());
        }

        for (visual_lod, divisions) in [
            (3, 8),
            (-1, 8),
            (0, 0),
            (0, -2),
            (0, i32::MAX),
            (
                0,
                i32::try_from(MAX_FOREST_GRID_DIVISIONS + 1).unwrap_or(i32::MAX),
            ),
        ] {
            assert!(forest_grid_arguments(ptr::null(), visual_lod, divisions).is_none());
        }

        assert!(forest_grid_arguments(ptr::null(), 0, 8).is_some());

        let mut output = ExportMeshGrid {
            handle: ptr::dangling_mut(),
            data: ptr::dangling(),
            length: 13,
        };
        unsafe {
            CreateForestFoliageMeshGrid(ptr::null(), ptr::null(), 0, 8, &raw mut output);
        }
        assert!(output.handle.is_null());
        assert!(output.data.is_null());
        assert_eq!(output.length, 0);
    }

    #[test]
    fn reed_options_forward_every_setting() {
        let native = MotuReedOptions {
            bankWidthMetres: 1.0,
            patchSizeMetres: 2.0,
            coverageThreshold: 0.3,
            spacingMetres: 0.4,
            rushRatio: 0.5,
            minimumHeightMetres: 0.6,
            maximumHeightMetres: 0.7,
            maximumSlopeDegrees: 8.0,
        };
        let options = ReedOptions::from(native);
        assert_eq!(
            options,
            ReedOptions {
                bank_width_metres: 1.0,
                patch_size_metres: 2.0,
                coverage_threshold: 0.3,
                spacing_metres: 0.4,
                rush_ratio: 0.5,
                minimum_height_metres: 0.6,
                maximum_height_metres: 0.7,
                maximum_slope_degrees: 8.0,
            }
        );
    }

    #[test]
    fn reed_grid_null_island_leaves_a_default_export() {
        let mut output = ExportMeshGrid {
            handle: ptr::dangling_mut(),
            data: ptr::dangling(),
            length: 13,
        };
        unsafe { CreateReedMeshGrid(ptr::null(), &raw mut output) };
        assert!(output.handle.is_null());
        assert!(output.data.is_null());
        assert_eq!(output.length, 0);
    }

    #[test]
    fn fern_grid_null_island_leaves_a_default_export() {
        let mut output = ExportMeshGrid {
            handle: ptr::dangling_mut(),
            data: ptr::dangling(),
            length: 13,
        };
        unsafe { CreateFernMeshGrid(ptr::null(), &raw mut output) };
        assert!(output.handle.is_null());
        assert!(output.data.is_null());
        assert_eq!(output.length, 0);
    }

    #[test]
    fn sky_dome_export_uses_standard_mesh_ownership() {
        let mut output = ExportMesh::default();
        // SAFETY: output is writable and is released exactly once below.
        unsafe { CreateSkyDome(&raw mut output) };
        assert!(!output.handle.is_null());
        assert!(!output.vertices.data.is_null());
        assert_eq!(output.vertices.length, output.normals.length);
        assert_eq!(output.vertices.length, output.uv.length);
        assert!(output.vertices.length > 0);
        assert!(output.triangles.length > 0);
        assert_eq!(output.material.length, 0);
        assert_eq!(output.environment.length, 0);

        // SAFETY: output owns the handle returned by CreateSkyDome.
        unsafe { ReleaseMesh(&raw mut output) };
        assert!(output.handle.is_null());
        assert!(output.vertices.data.is_null());
        assert!(output.triangles.data.is_null());
    }

    #[test]
    fn sky_dome_null_output_is_safe() {
        // SAFETY: the API explicitly accepts a null output as a no-op.
        unsafe { CreateSkyDome(ptr::null_mut()) };
    }

    #[test]
    fn cloud_weather_map_export_has_matching_ownership() {
        let mut output = ExportCloudWeatherMap::default();
        // SAFETY: output is writable and is released exactly once below.
        let created = unsafe { CreateCloudWeatherMap(73, 64, &raw mut output) };
        assert_eq!(created, 1);
        assert!(!output.handle.is_null());
        assert!(!output.rgba.is_null());
        assert_eq!(output.width, 64);
        assert_eq!(output.height, 64);

        // SAFETY: output owns the handle returned above.
        unsafe { ReleaseCloudWeatherMap(&raw mut output) };
        assert!(output.handle.is_null());
        assert!(output.rgba.is_null());
        assert_eq!(output.width, 0);
        assert_eq!(output.height, 0);
    }

    #[test]
    fn cloud_weather_map_rejects_invalid_inputs_and_null_outputs() {
        let mut output = ExportCloudWeatherMap {
            handle: ptr::dangling_mut(),
            width: 12,
            height: 13,
            rgba: ptr::dangling(),
        };
        // SAFETY: output is writable; invalid input must leave it defaulted.
        assert_eq!(unsafe { CreateCloudWeatherMap(1, 48, &raw mut output) }, 0);
        assert!(output.handle.is_null());
        assert!(output.rgba.is_null());
        // SAFETY: null outputs are explicitly accepted as no-ops.
        assert_eq!(unsafe { CreateCloudWeatherMap(1, 64, ptr::null_mut()) }, 0);
        unsafe { ReleaseCloudWeatherMap(ptr::null_mut()) };
    }

    #[test]
    fn forest_grid_rejects_non_finite_bounds_directly() {
        let area = ExportArea {
            min: Vec3::new(0.0, 0.0, f32::INFINITY),
            max: Vec3::new(1.0, 1.0, f32::MAX),
        };
        assert!(forest_grid_arguments(&raw const area, 0, 8).is_none());
    }

    #[test]
    fn forest_grid_null_output_is_safe() {
        unsafe {
            CreateForestWoodMeshGrid(ptr::null(), ptr::null(), 0, 8, ptr::null_mut());
            CreateForestTrunkColliders(ptr::null(), ptr::null_mut());
        }
    }

    #[test]
    fn forest_trunk_collider_null_island_leaves_a_default_export() {
        let mut output = ExportForestTrunkColliders {
            handle: ptr::dangling_mut(),
            data: ptr::dangling(),
            length: 13,
        };
        unsafe {
            CreateForestTrunkColliders(ptr::null(), &raw mut output);
        }
        assert!(output.handle.is_null());
        assert!(output.data.is_null());
        assert_eq!(output.length, 0);
    }

    #[test]
    fn forest_grid_default_bounds_are_valid() {
        let (bounds, visual_lod, divisions, tile_count) =
            forest_grid_arguments(ptr::null(), 2, 8).expect("default bounds are valid");
        assert_eq!(visual_lod, 2);
        assert_eq!(divisions, 8);
        assert_eq!(tile_count, 64);
        assert_eq!(bounds, BoundingBox::default());
    }

    /*
     * Keep the valid-argument FFI call separate from the direct validation
     * tests above: a null island should still reset the output without
     * allocating a grid.
     */
    #[test]
    fn forest_grid_null_island_leaves_a_default_export() {
        let mut output = ExportMeshGrid {
            handle: ptr::dangling_mut(),
            data: ptr::dangling(),
            length: 13,
        };
        unsafe {
            CreateForestWoodMeshGrid(ptr::null(), ptr::null(), 0, 8, &raw mut output);
        }
        assert!(output.handle.is_null());
        assert!(output.data.is_null());
        assert_eq!(output.length, 0);
    }

    #[test]
    fn land_bird_perch_export_null_arguments_are_safe() {
        let mut output = ExportLandBirdPerches::default();
        // SAFETY: null arguments and repeated release of reset exports are supported.
        unsafe {
            CreateLandBirdPerches(ptr::null(), 64, ptr::null_mut());
            CreateLandBirdPerches(ptr::null(), 64, &raw mut output);
            ReleaseLandBirdPerches(&raw mut output);
            ReleaseLandBirdPerches(&raw mut output);
            ReleaseLandBirdPerches(ptr::null_mut());
        }
        assert!(output.handle.is_null() && output.data.is_null());
        assert_eq!(output.length, 0);
    }

    #[test]
    fn boulder_export_null_arguments_are_safe() {
        let mut output = ExportBoulderColliders::default();
        // SAFETY: null arguments are supported and output remains owned here.
        unsafe {
            CreateBoulderColliders(ptr::null(), ptr::null_mut());
            CreateBoulderColliders(ptr::null(), &raw mut output);
            ReleaseBoulderColliders(&raw mut output);
            ReleaseBoulderColliders(ptr::null_mut());
        }
        assert!(output.handle.is_null() && output.data.is_null());
        assert_eq!(output.length, 0);
    }

    #[test]
    #[allow(clippy::too_many_lines)] // One fixture exercises paired native allocation lifetimes.
    fn forest_grid_valid_lifecycle_on_a_small_island() {
        let terrain_options = IslandOptions {
            terrain_size: 16,
            ..IslandOptions::default()
        };
        let forest_options = ForestOptions {
            noise_threshold: 0.0,
            prototype_count: 1,
            ..ForestOptions::default()
        };
        let island = Island::generate_with_forest(2018, terrain_options, forest_options)
            .expect("small island generation should succeed");
        if let Ok(path) = std::env::var("MOTU_LAND_PERCH_FIXTURE") {
            island
                .save(path)
                .expect("save optional Unity native interop fixture");
        }
        let expected_collider_count = i32::try_from(island.forest_meshes().trees.len()).unwrap();
        let expected_log_count = i32::try_from(island.forest_meshes().logs.len()).unwrap();
        let expected_boulder_count = i32::try_from(island.decorations().boulders.len()).unwrap();
        assert!(expected_log_count > 0, "fixture must contain fallen wood");
        let handle = Box::into_raw(Box::new(island)).cast::<c_void>();

        // SAFETY: handle is a freshly allocated Island and each output is a
        // distinct writable value released through its paired grid function.
        unsafe {
            let expected = island_ref(handle).unwrap().land_bird_perches(64);
            assert!(
                !expected.is_empty(),
                "real generated forest should have treetop perches"
            );
            let mut land = ExportLandBirdPerches::default();
            CreateLandBirdPerches(handle, 64, &raw mut land);
            assert!(!land.handle.is_null());
            let records = std::slice::from_raw_parts(land.data, land.length as usize);
            assert_eq!(records, expected);
            let mut tiles = std::collections::HashSet::new();
            for record in records {
                assert!(record.position.is_finite() && record.position.z > 0.0);
                assert!(tiles.insert(record.tile));
            }
            eprintln!(
                "Generated land bird perches: {} ({} tree, {} cliff)",
                records.len(),
                records.iter().filter(|p| p.kind == 0).count(),
                records.iter().filter(|p| p.kind == 1).count()
            );
            ReleaseLandBirdPerches(&raw mut land);
            assert!(land.handle.is_null() && land.data.is_null() && land.length == 0);
            CreateLandBirdPerches(handle, 0, &raw mut land);
            assert!(land.handle.is_null());
            let mut horizon = ExportMesh::default();
            CreateIslandLod3Mesh(handle, &raw mut horizon);
            assert!(!horizon.handle.is_null());
            assert!(horizon.vertices.length > 0);
            assert!(horizon.triangles.length > 0);
            assert_eq!(horizon.normals.length, 0);
            assert_eq!(horizon.uv.length, 0);
            assert_eq!(horizon.material.length, 0);
            assert_eq!(horizon.environment.length, 0);
            let source = island_ref(handle).unwrap().lod(2).unwrap();
            assert!((horizon.triangles.length as usize) < source.triangles.len());
            ReleaseMesh(&raw mut horizon);
            assert!(horizon.handle.is_null());

            let mut wood_lod2 = ExportMeshGrid::default();
            CreateForestWoodMeshGrid(handle, ptr::null(), 2, 2, &raw mut wood_lod2);
            assert!(!wood_lod2.handle.is_null());
            assert_eq!(wood_lod2.length, 4);
            let wood_tiles = std::slice::from_raw_parts(wood_lod2.data, 4);
            assert!(wood_tiles.iter().any(|tile| tile.vertices.length > 0));
            assert!(wood_tiles.iter().all(|tile| {
                !tile.handle.is_null()
                    && tile.normals.length == tile.vertices.length
                    && tile.uv.length == tile.vertices.length
                    && tile.material.length == tile.vertices.length
                    && tile.environment.length == tile.vertices.length
                    && tile.triangles.length % 3 == 0
            }));
            let mut log_colliders = ExportForestTrunkColliders::default();
            CreateForestLogColliders(handle, &raw mut log_colliders);
            assert!(!log_colliders.handle.is_null());
            assert_eq!(log_colliders.length, expected_log_count);
            let static_vertices = wood_tiles
                .iter()
                .map(|tile| {
                    std::slice::from_raw_parts(tile.material.data, tile.material.length as usize)
                        .iter()
                        .filter(|v| v.w < 0.3)
                        .count()
                })
                .sum::<usize>();
            assert_eq!(static_vertices, expected_log_count as usize * 18);
            ReleaseForestTrunkColliders(&raw mut log_colliders);
            assert!(log_colliders.handle.is_null());

            let mut boulder_colliders = ExportBoulderColliders::default();
            CreateBoulderColliders(handle, &raw mut boulder_colliders);
            assert!(!boulder_colliders.handle.is_null());
            assert!(expected_boulder_count > 0);
            assert_eq!(boulder_colliders.length, expected_boulder_count);
            ReleaseBoulderColliders(&raw mut boulder_colliders);
            assert!(boulder_colliders.handle.is_null());

            let mut trunk_colliders = ExportForestTrunkColliders::default();
            CreateForestTrunkColliders(handle, &raw mut trunk_colliders);
            assert!(!trunk_colliders.handle.is_null());
            assert_eq!(trunk_colliders.length, expected_collider_count);
            let collider_values =
                std::slice::from_raw_parts(trunk_colliders.data, trunk_colliders.length as usize);
            assert!(collider_values.iter().all(|collider| {
                collider.bottom.is_finite()
                    && collider.top.is_finite()
                    && collider.owner.is_finite()
                    && collider.radius.is_finite()
                    && collider.radius > 0.0
                    && collider.top != collider.bottom
            }));

            let mut foliage_lod1 = ExportMeshGrid::default();
            let mut foliage_lod2 = ExportMeshGrid::default();
            CreateForestFoliageMeshGrid(handle, ptr::null(), 1, 2, &raw mut foliage_lod1);
            CreateForestFoliageMeshGrid(handle, ptr::null(), 2, 2, &raw mut foliage_lod2);
            assert!(!foliage_lod1.handle.is_null());
            assert!(!foliage_lod2.handle.is_null());
            assert_eq!(foliage_lod1.length, 4);
            assert_eq!(foliage_lod2.length, 4);
            let mut reeds = ExportMeshGrid::default();
            CreateReedMeshGrid(handle, &raw mut reeds);
            assert!(!reeds.handle.is_null());
            let expected_reed_tiles =
                i32::try_from(REED_TILE_RESOLUTION * REED_TILE_RESOLUTION).unwrap();
            assert_eq!(reeds.length, expected_reed_tiles);
            let reed_tiles = std::slice::from_raw_parts(reeds.data, reeds.length as usize);
            assert!(reed_tiles.iter().all(|tile| {
                !tile.handle.is_null()
                    && tile.normals.length == tile.vertices.length
                    && tile.uv.length == tile.vertices.length
                    && tile.material.length == tile.vertices.length
                    && tile.environment.length == tile.vertices.length
                    && tile.triangles.length % 3 == 0
            }));
            let mut ferns = ExportMeshGrid::default();
            CreateFernMeshGrid(handle, &raw mut ferns);
            assert!(!ferns.handle.is_null());
            let expected_fern_tiles =
                i32::try_from(FERN_TILE_RESOLUTION * FERN_TILE_RESOLUTION).unwrap();
            assert_eq!(ferns.length, expected_fern_tiles);
            let fern_tiles = std::slice::from_raw_parts(ferns.data, ferns.length as usize);
            assert!(fern_tiles.iter().all(|tile| {
                !tile.handle.is_null()
                    && tile.normals.length == tile.vertices.length
                    && tile.uv.length == tile.vertices.length
                    && tile.material.length == tile.vertices.length
                    && tile.environment.length == tile.vertices.length
                    && tile.triangles.length % 3 == 0
            }));
            ReleaseMeshGrid(&raw mut wood_lod2);
            assert!(wood_lod2.handle.is_null());
            ReleaseForestTrunkColliders(&raw mut trunk_colliders);
            assert!(trunk_colliders.handle.is_null());
            assert!(!foliage_lod1.handle.is_null());
            ReleaseMeshGrid(&raw mut foliage_lod1);
            ReleaseMeshGrid(&raw mut foliage_lod2);
            ReleaseMeshGrid(&raw mut reeds);
            ReleaseMeshGrid(&raw mut ferns);
            assert!(foliage_lod1.handle.is_null());
            assert!(foliage_lod2.handle.is_null());
            assert!(reeds.handle.is_null());
            assert!(ferns.handle.is_null());
            ReleaseMotu(handle);
        }
    }

    #[test]
    fn null_island_leaves_a_default_sea_mask_export() {
        let mut output = ExportSeaMask {
            handle: ptr::dangling_mut::<u8>().cast(),
            width: 7,
            height: 9,
            rgba: ptr::dangling(),
        };
        unsafe { CreateSeaMask(ptr::null(), 16, &raw mut output) };
        assert!(output.handle.is_null());
        assert!(output.rgba.is_null());
        assert_eq!(output.width, 0);
        assert_eq!(output.height, 0);
    }

    fn terrain_attributes_match(mesh: &ExportMesh) -> bool {
        mesh.uv.length == mesh.vertices.length
            && mesh.material.length == mesh.vertices.length
            && mesh.environment.length == mesh.vertices.length
    }

    unsafe fn assert_material_channels(mesh: &ExportMesh) {
        let values = unsafe {
            std::slice::from_raw_parts(mesh.material.data, mesh.material.length as usize)
        };
        if let Some((index, value)) = values.iter().enumerate().find(|(_, value)| {
            !value.is_finite()
                || !value.cmpge(Vec4::ZERO).all()
                || value.x > 1.0
                || value.y > 1.0
                || value.z > 1.0
                || value.w > 1.0
        }) {
            panic!("invalid material value at {index}: {value:?}");
        }
        assert!(values.iter().any(|value| value.x > 0.1));
        assert!(values.iter().any(|value| value.y > 0.1));
        assert!(values.iter().any(|value| value.z > 0.9));
        assert!(values.iter().any(|value| value.z == 0.0));
        assert!(values.iter().any(|value| value.w > 0.9));
        assert!(values.iter().any(|value| value.w == 0.0));
    }

    unsafe fn assert_environment_channels(mesh: &ExportMesh) {
        let values = unsafe {
            std::slice::from_raw_parts(mesh.environment.data, mesh.environment.length as usize)
        };
        if let Some((index, value)) = values.iter().enumerate().find(|(_, value)| {
            !value.is_finite() || !value.cmpge(Vec2::ZERO).all() || value.x > 1.0 || value.y > 1.0
        }) {
            panic!("invalid environment value at {index}: {value:?}");
        }
        assert!(values.iter().any(|value| value.x > 0.9));
        assert!(values.iter().any(|value| value.x == 0.0));
        assert!(values.iter().any(|value| value.y > 0.9));
        assert!(values.iter().any(|value| value.y == 0.0));
    }

    unsafe fn assert_waterfall_feet(handle: *const c_void) {
        let mut output = ExportWaterfallFeet::default();
        unsafe { CreateWaterfallFeet(handle, &raw mut output) };
        assert!(!output.handle.is_null());
        assert!(output.length > 0);
        let values = unsafe { std::slice::from_raw_parts(output.data, output.length as usize) };
        assert!(values.iter().all(|foot| {
            foot.position.is_finite()
                && foot.direction.is_finite()
                && (foot.direction.length() - 1.0).abs() < 1.0e-4
                && foot.half_width.is_finite()
                && foot.half_width > 0.0
                && foot.drop.is_finite()
                && foot.drop > 0.0
        }));
        unsafe { ReleaseWaterfallFeet(&raw mut output) };
        assert!(output.handle.is_null());
    }

    unsafe fn assert_sea_mask(handle: *const c_void) {
        let mut sea_mask = ExportSeaMask::default();
        unsafe { CreateSeaMask(handle, 16, &raw mut sea_mask) };
        assert!(!sea_mask.handle.is_null());
        assert_eq!(sea_mask.width, 16);
        assert_eq!(sea_mask.height, 16);
        assert!(!sea_mask.rgba.is_null());
        let pixels = unsafe { std::slice::from_raw_parts(sea_mask.rgba, 16 * 16 * 4) };
        assert_eq!(pixels.len(), 16 * 16 * 4);
        unsafe { ReleaseSeaMask(&raw mut sea_mask) };
        assert!(sea_mask.handle.is_null());
        assert!(sea_mask.rgba.is_null());
        assert_eq!(sea_mask.width, 0);
        assert_eq!(sea_mask.height, 0);
    }

    fn test_options() -> MotuOptions {
        MotuOptions {
            maxZ: 0.2,
            waterRatio: 0.6,
            slopeMultiplier: 1.3,
            coastalSlopeMultiplier: 1.0,
            continentalNoiseFrequency: 2.2,
            detailNoiseFrequency: 12.0,
            hydraulicErosionStrength: 0.25,
            hydraulicDepositionStrength: 1.5,
            hydraulicDepositionSlopeDegrees: 12.0,
            riverSourceCatchmentHectares: 0.05,
            riverSourceSteepCatchmentMultiplier: 4.0,
            riverSourceElevationBoost: 9.0,
            riverSourceWidthMetres: 2.0,
            riverMaximumWidthMetres: 14.0,
            riverSourceDepthMetres: 0.35,
            riverMaximumDepthMetres: 2.0,
            continentalNoiseStrength: 0.78,
            detailNoiseStrength: 0.22,
            landMassOffset: 0.0,
            initialSoilDepthMetres: 0.0,
            seabedDepthDistanceRatio: 0.1,
        }
    }

    fn test_forest_options() -> MotuForestOptions {
        MotuForestOptions {
            patchSizeMetres: 200.0,
            noiseThreshold: 0.62,
            noiseOctaves: 4,
            snowlineMetres: 100.0,
            prototypeCount: 8,
            minimumScale: 0.85,
            maximumScale: 1.15,
            fallenLogDensity: 0.18,
        }
    }

    #[test]
    fn motu_forest_options_forward_settings() {
        let forest = ForestOptions::from(test_forest_options());
        assert!((forest.patch_size_metres - 200.0).abs() < f32::EPSILON);
        assert!((forest.noise_threshold - 0.62).abs() < f32::EPSILON);
        assert_eq!(forest.noise_octaves, 4);
        assert!((forest.snowline_metres - 100.0).abs() < f32::EPSILON);
        assert_eq!(forest.prototype_count, 8);
        assert!((forest.minimum_scale - 0.85).abs() < f32::EPSILON);
        assert!((forest.maximum_scale - 1.15).abs() < f32::EPSILON);
    }

    #[test]
    fn motu_options_forward_initial_soil_depth() {
        let options = IslandOptions::from(MotuOptions {
            initialSoilDepthMetres: 2.5,
            ..test_options()
        });
        assert!((options.initial_soil_depth_metres - 2.5).abs() < f32::EPSILON);
    }

    #[test]
    fn motu_options_forward_seabed_depth_ratio() {
        let options = IslandOptions::from(MotuOptions {
            seabedDepthDistanceRatio: 0.25,
            ..test_options()
        });
        assert!((options.seabed_depth_distance_ratio - 0.25).abs() < f32::EPSILON);
    }

    #[test]
    fn motu_options_forward_terrain_noise_settings() {
        let native = MotuOptions {
            continentalNoiseFrequency: 4.5,
            continentalNoiseStrength: 1.25,
            detailNoiseFrequency: 27.0,
            detailNoiseStrength: 0.4,
            landMassOffset: -0.3,
            ..test_options()
        };
        let options = IslandOptions::from(native);

        assert!((options.continental_noise_frequency - 4.5).abs() < f32::EPSILON);
        assert!((options.continental_noise_strength - 1.25).abs() < f32::EPSILON);
        assert!((options.detail_noise_frequency - 27.0).abs() < f32::EPSILON);
        assert!((options.detail_noise_strength - 0.4).abs() < f32::EPSILON);
        assert!((options.land_mass_offset - -0.3).abs() < f32::EPSILON);
    }

    #[test]
    fn generation_method_availability_matches_compiled_features() {
        assert_eq!(
            IsMotuGenerationMethodAvailable(GenerationMethod::Cpu.tag()),
            1
        );
        assert_eq!(
            IsMotuGenerationMethodAvailable(GenerationMethod::Gpu.tag()),
            u8::from(cfg!(feature = "gpu-generation"))
        );
        assert_eq!(IsMotuGenerationMethodAvailable(u8::MAX), 0);
    }

    #[test]
    fn invalid_generation_method_rejects_island_creation() {
        // SAFETY: the invalid method is rejected before either null option
        // pointer needs to be read.
        let handle =
            unsafe { CreateMotuWithForestAndMethod(2018, ptr::null(), ptr::null(), u8::MAX) };
        assert!(handle.is_null());
    }

    #[test]
    fn invalid_forest_options_reject_island_creation() {
        let options = test_options();
        let mut forest_options = test_forest_options();
        forest_options.noiseThreshold = f32::NAN;
        // SAFETY: the options pointer is valid for this call; validation must
        // reject it before terrain generation allocates an island.
        let handle = unsafe {
            CreateMotuWithForestAndMethod(
                2018,
                &raw const options,
                &raw const forest_options,
                GenerationMethod::Cpu.tag(),
            )
        };
        assert!(handle.is_null());
    }

    #[test]
    fn river_tiles_keep_standing_water_uvs_at_the_outlet() {
        let left = Vec3::new(0.25, 0.375, 0.1);
        let right = Vec3::new(0.75, 0.375, 0.1);
        let vertices = vec![
            left,
            Vec3::new(0.5, 0.25, 0.09),
            right,
            left,
            right,
            Vec3::new(0.5, 0.45, 0.1),
        ];
        let mut uv = vec![Vec2::ZERO; 3];
        uv.extend(vertices[3..].iter().map(|p| Vec2::new(-1.0 - p.x, p.y)));
        let water = Mesh {
            vertices,
            normals: vec![Vec3::Z; 6],
            triangles: vec![0, 1, 2, 3, 4, 5],
            uv,
        };
        let crop = BoundingBox::new(Vec3::new(0.375, 0.1, 0.0), Vec3::new(0.625, 0.6, 1.0));
        for (bounds, divisions) in [(BoundingBox::default(), 2), (crop, 1)] {
            let tiles = slice_river_mesh_grid(&water, bounds, divisions);
            for tile in tiles.iter().filter(|tile| !tile.triangles.is_empty()) {
                let mut lake_faces = 0;
                let mut river_faces = 0;
                for face in tile.triangles.chunks_exact(3) {
                    let count = face
                        .iter()
                        .filter(|&&index| tile.uv[index as usize].x < -0.5)
                        .count();
                    assert!(count == 0 || count == 3, "outlet triangle blends UV charts");
                    lake_faces += usize::from(count == 3);
                    river_faces += usize::from(count == 0);
                }
                assert!(lake_faces > 0 && river_faces > 0);
            }
        }
    }

    unsafe fn assert_river_exports(handle: *const c_void) {
        let mut river_grid = ExportMeshGrid::default();
        unsafe { CreateRiverMeshGrid(handle, ptr::null(), 8, &raw mut river_grid) };
        assert!(!river_grid.handle.is_null());
        assert_eq!(river_grid.length, 64);
        let river_tiles =
            unsafe { std::slice::from_raw_parts(river_grid.data, river_grid.length as usize) };
        assert!(river_tiles.iter().any(|tile| tile.triangles.length > 0));
        assert!(
            river_tiles
                .iter()
                .all(|tile| tile.uv.length == tile.vertices.length && tile.material.length == 0)
        );
        unsafe { ReleaseMeshGrid(&raw mut river_grid) };
        assert!(river_grid.handle.is_null());

        let mut river_rock_grid = ExportMeshGrid::default();
        unsafe { CreateRiverRockMeshGrid(handle, ptr::null(), 8, &raw mut river_rock_grid) };
        assert!(!river_rock_grid.handle.is_null());
        assert_eq!(river_rock_grid.length, 64);
        let river_rock_tiles = unsafe {
            std::slice::from_raw_parts(river_rock_grid.data, river_rock_grid.length as usize)
        };
        assert!(river_rock_tiles.iter().all(|tile| {
            tile.normals.length == tile.vertices.length
                && tile.uv.length == 0
                && tile.material.length == 0
        }));
        unsafe { ReleaseMeshGrid(&raw mut river_rock_grid) };
        assert!(river_rock_grid.handle.is_null());

        unsafe { assert_waterfall_feet(handle) };
    }

    #[test]
    #[ignore = "slow export API lifecycle test; run explicitly when the export API changes"]
    #[allow(clippy::too_many_lines)]
    fn ffi_allocations_have_matching_release_functions() {
        let options = test_options();
        let mut forest_options = test_forest_options();
        // Keep this broad allocation smoke test focused on ABI ownership. The
        // small-island test above exercises the same forest grids without
        // asking the historical terrain fixture to assemble a large forest.
        forest_options.noiseThreshold = 1.0;
        forest_options.prototypeCount = 1;
        // SAFETY: this test passes valid pointers and releases every returned
        // allocation exactly once through its paired ABI function.
        unsafe {
            let mut tree_lod0_wood = ExportMesh::default();
            let mut tree_lod0_foliage = ExportMesh::default();
            let mut tree_lod1_wood = ExportMesh::default();
            let mut tree_lod1_foliage = ExportMesh::default();
            CreateProceduralTree(
                2018,
                &raw mut tree_lod0_wood,
                &raw mut tree_lod0_foliage,
                &raw mut tree_lod1_wood,
                &raw mut tree_lod1_foliage,
            );
            for tree_mesh in [
                &raw mut tree_lod0_wood,
                &raw mut tree_lod0_foliage,
                &raw mut tree_lod1_wood,
                &raw mut tree_lod1_foliage,
            ] {
                assert!(!(*tree_mesh).handle.is_null());
                assert!((*tree_mesh).triangles.length > 0);
                assert_eq!((*tree_mesh).vertices.length, (*tree_mesh).normals.length);
                ReleaseMesh(tree_mesh);
            }

            let handle = CreateMotuWithForest(2018, &raw const options, &raw const forest_options);
            assert!(!handle.is_null());

            let mut mesh = ExportMesh::default();
            CreateMesh(handle, ptr::null(), 2, 0, &raw mut mesh);
            assert!(!mesh.handle.is_null());
            assert!(mesh.triangles.length > 0);
            assert!(terrain_attributes_match(&mesh));
            ReleaseMesh(&raw mut mesh);

            let mut support = ExportMesh::default();
            CreateSupportMesh(handle, ptr::null(), 0, &raw mut support);
            assert!(!support.handle.is_null());
            assert!(support.triangles.length > 0);
            assert!(terrain_attributes_match(&support));
            assert_material_channels(&support);
            assert_environment_channels(&support);
            ReleaseMesh(&raw mut support);

            let mut grid = ExportMeshGrid::default();
            CreateMeshGrid(handle, ptr::null(), 2, 8, 0, &raw mut grid);
            assert!(!grid.handle.is_null());
            assert_eq!(grid.length, 64);
            let tiles = std::slice::from_raw_parts(grid.data, grid.length as usize);
            assert!(tiles.iter().any(|tile| tile.triangles.length > 0));
            assert!(tiles.iter().all(terrain_attributes_match));
            ReleaseMeshGrid(&raw mut grid);
            assert!(grid.handle.is_null());

            let mut forest_wood_lod2 = ExportMeshGrid::default();
            CreateForestWoodMeshGrid(handle, ptr::null(), 2, 8, &raw mut forest_wood_lod2);
            assert!(!forest_wood_lod2.handle.is_null());
            assert_eq!(forest_wood_lod2.length, 64);
            let forest_wood_lod2_tiles =
                std::slice::from_raw_parts(forest_wood_lod2.data, forest_wood_lod2.length as usize);
            assert!(
                forest_wood_lod2_tiles
                    .iter()
                    .any(|tile| tile.triangles.length > 0)
            );
            assert!(forest_wood_lod2_tiles.iter().all(|tile| {
                tile.normals.length == tile.vertices.length
                    && tile.uv.length == tile.vertices.length
                    && tile.material.length == tile.vertices.length
            }));

            let mut forest_trunk_colliders = ExportForestTrunkColliders::default();
            CreateForestTrunkColliders(handle, &raw mut forest_trunk_colliders);
            assert!(!forest_trunk_colliders.handle.is_null());
            assert!(forest_trunk_colliders.length > 0);

            let mut forest_foliage_lod1 = ExportMeshGrid::default();
            let mut forest_foliage_lod2 = ExportMeshGrid::default();
            CreateForestFoliageMeshGrid(handle, ptr::null(), 1, 8, &raw mut forest_foliage_lod1);
            CreateForestFoliageMeshGrid(handle, ptr::null(), 2, 8, &raw mut forest_foliage_lod2);
            assert!(!forest_foliage_lod1.handle.is_null());
            assert!(!forest_foliage_lod2.handle.is_null());
            assert_eq!(forest_foliage_lod1.length, 64);
            assert_eq!(forest_foliage_lod2.length, 64);
            let foliage_lod1_tiles = std::slice::from_raw_parts(forest_foliage_lod1.data, 64);
            let foliage_lod2_tiles = std::slice::from_raw_parts(forest_foliage_lod2.data, 64);
            assert!(
                foliage_lod1_tiles
                    .iter()
                    .zip(foliage_lod2_tiles)
                    .all(|(lod1, lod2)| {
                        lod1.vertices.length == lod2.vertices.length
                            && lod1.normals.length == lod2.normals.length
                            && lod1.triangles.length == lod2.triangles.length
                            && lod1.uv.length == lod2.uv.length
                    })
            );
            ReleaseMeshGrid(&raw mut forest_wood_lod2);
            assert!(forest_wood_lod2.handle.is_null());
            ReleaseForestTrunkColliders(&raw mut forest_trunk_colliders);
            assert!(forest_trunk_colliders.handle.is_null());
            assert!(!forest_foliage_lod1.handle.is_null());
            ReleaseMeshGrid(&raw mut forest_foliage_lod1);
            ReleaseMeshGrid(&raw mut forest_foliage_lod2);
            assert!(forest_foliage_lod1.handle.is_null());
            assert!(forest_foliage_lod2.handle.is_null());

            assert_river_exports(handle);

            let height_map = CreateHeightMap(handle, 16);
            assert!(!height_map.is_null());
            assert_eq!((*height_map).width, 16);
            ReleaseHeightMap(height_map);
            assert!(CreateTerrainColliderHeightMap(handle, 32).is_null());
            assert!(CreateTerrainColliderHeightMap(handle, 66).is_null());
            assert!(CreateTerrainColliderHeightMap(ptr::null(), 65).is_null());
            ReleaseTerrainColliderHeightMap(ptr::null_mut());

            let normal_map = CreateNormalMap(handle, 0, 16);
            assert!(!normal_map.is_null());
            ReleaseNormalMap(normal_map);

            let mut surface_maps = ExportSurfaceMaps::default();
            CreateSurfaceMaps(handle, 1, 16, &raw mut surface_maps);
            assert!(!surface_maps.handle.is_null());
            assert_eq!(surface_maps.width, 16);
            assert_eq!(surface_maps.height, 16);
            assert!(!surface_maps.normalRgb.is_null());
            assert!(!surface_maps.occlusion.is_null());
            ReleaseSurfaceMaps(&raw mut surface_maps);
            assert!(surface_maps.handle.is_null());

            assert_sea_mask(handle);

            let foliage = ExportFoliageData(handle, 16);
            assert!(!foliage.is_null());
            ReleaseFoliageData(foliage);

            let mut decoration = ExportDecoration::default();
            GetDecoration(handle, &raw mut decoration);
            if decoration.trees.length > 0 {
                let prototype = TreeMeshPrototype {
                    offset: 0,
                    scale: 1.0 / 8192.0,
                };
                let prototypes = TreeMeshPrototypes {
                    prototypes: &raw const prototype,
                    length: 1,
                };
                let mut billboards = ExportTreeBillboardsArray::default();
                CreateTreeBillboards(handle, &raw const prototypes, &raw mut billboards);
                assert!(billboards.octants[0].mesh.vertices.length > 0);
                ReleaseTreeBillboards(&raw mut billboards);
            }

            ReleaseMotu(handle);
        }
    }

    #[test]
    fn procedural_tree_exports_independently_releasable_meshes() {
        // SAFETY: the test supplies distinct writable outputs and releases
        // both handles exactly once.
        unsafe {
            let mut untouched = ExportMesh::default();
            CreateProceduralTree(
                7,
                &raw mut untouched,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
            );
            assert!(untouched.handle.is_null());

            let mut lod0_wood = ExportMesh::default();
            let mut lod0_foliage = ExportMesh::default();
            let mut lod1_wood = ExportMesh::default();
            let mut lod1_foliage = ExportMesh::default();
            CreateProceduralTree(
                7,
                &raw mut lod0_wood,
                &raw mut lod0_foliage,
                &raw mut lod1_wood,
                &raw mut lod1_foliage,
            );
            assert!(lod0_wood.vertices.length > lod1_wood.vertices.length);
            assert!(lod0_foliage.vertices.length > lod1_foliage.vertices.length);
            assert_eq!(lod0_wood.material.length, lod0_wood.vertices.length);
            assert_eq!(lod1_wood.material.length, lod1_wood.vertices.length);
            assert_eq!(lod0_foliage.material.length, lod0_foliage.vertices.length);
            assert_eq!(lod1_foliage.material.length, lod1_foliage.vertices.length);
            assert_eq!(lod0_foliage.uv.length, lod0_foliage.vertices.length);
            assert_eq!(lod1_foliage.uv.length, lod1_foliage.vertices.length);
            for tree_mesh in [
                &raw mut lod0_wood,
                &raw mut lod0_foliage,
                &raw mut lod1_wood,
                &raw mut lod1_foliage,
            ] {
                assert!(!(*tree_mesh).handle.is_null());
                assert!((*tree_mesh).vertices.length > 0);
                assert_eq!((*tree_mesh).vertices.length, (*tree_mesh).normals.length);
                assert!((*tree_mesh).triangles.length > 0);
                ReleaseMesh(tree_mesh);
                assert!((*tree_mesh).handle.is_null());
            }
        }
    }

    #[test]
    fn terrain_collider_heightmap_dimensions_share_tile_edges() {
        assert_eq!(terrain_collider_heightmap_dimension(33), Some(2049));
        assert_eq!(terrain_collider_heightmap_dimension(65), Some(4097));
        assert_eq!(terrain_collider_heightmap_dimension(129), Some(8193));
        assert_eq!(terrain_collider_heightmap_dimension(32), None);
        assert_eq!(terrain_collider_heightmap_dimension(66), None);
        assert_eq!(terrain_collider_heightmap_dimension(0), None);

        for samples_per_tile in [33, 65, 129] {
            let dimension = terrain_collider_heightmap_dimension(samples_per_tile).unwrap();
            let intervals_per_tile = samples_per_tile - 1;
            for tile in 0..TERRAIN_COLLIDER_TILE_COUNT - 1 {
                let right_edge = tile * intervals_per_tile + intervals_per_tile;
                let next_left_edge = (tile + 1) * intervals_per_tile;
                assert_eq!(right_edge, next_left_edge);
                assert!(right_edge < dimension);
            }
        }
    }
}
