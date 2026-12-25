//! Additive owned JSON boundary for engine-independent town terrain and clearance.
#[cfg(test)]
mod colony_tests;
mod sign_names;

use super::{Island, c_char, c_void};
use crate::{
    DecorationClearance, ISLAND_WORLD_METRES, Terrain, TownProtectedTerrain, TownStairFoot, Vec2,
    roads::RoadNetwork,
};
use rayon::prelude::*;
use serde::Serialize;
use std::{
    cell::RefCell,
    ffi::{CStr, CString},
    ptr,
};

thread_local! {
    static LAST_ERROR: RefCell<CString> = RefCell::new(CString::default());
}

pub(super) fn error(message: &str) {
    let text = message.replace('\0', " ");
    LAST_ERROR.with(|cell| *cell.borrow_mut() = CString::new(text).expect("NUL removed"));
}

#[unsafe(no_mangle)]
pub extern "C" fn GetCoastalTownApiVersion() -> u32 {
    3
}

#[unsafe(no_mangle)]
pub extern "C" fn GetLastCoastalTownError() -> *const c_char {
    LAST_ERROR.with(|cell| cell.borrow().as_ptr())
}

#[derive(Serialize)]
struct HeightGrid {
    origin: [f32; 2],
    spacing: f32,
    width: usize,
    height: usize,
    heights: Vec<f32>,
}
#[derive(Serialize)]
struct RiverPolyline {
    points: Vec<[f32; 2]>,
    widths: Vec<f32>,
    join: Option<usize>,
}
#[derive(Serialize)]
struct TownInput {
    tile_seed: u64,
    sea_level: f32,
    terrain: HeightGrid,
    rivers: Vec<RiverPolyline>,
    protected_terrain: Vec<TownProtectedTerrain>,
}

#[allow(clippy::cast_precision_loss)] // Grid indices are at most 1000, exactly representable in f32.
fn terrain_input(island: &Island, tile_seed: u64, reserve_landing: bool) -> TownInput {
    const DIMENSION: usize = 1001;
    const SPACING: f32 = 2.;
    let mut heights = vec![0.; DIMENSION * DIMENSION];
    heights
        .par_chunks_mut(DIMENSION)
        .enumerate()
        .for_each(|(y, row)| {
            for (x, value) in row.iter_mut().enumerate() {
                let point = Vec2::new(x as f32 * SPACING, y as f32 * SPACING) / ISLAND_WORLD_METRES;
                *value = island.terrain().sample_accurate_surface(point).map_or_else(
                    || island.terrain().sample(point.x, point.y),
                    |hit| hit.position.z,
                ) * ISLAND_WORLD_METRES;
            }
        });
    let mut remap = vec![None; island.rivers().len()];
    let mut next = 0;
    for (index, river) in island.rivers().iter().enumerate() {
        if river.nodes.len() >= 2 {
            remap[index] = Some(next);
            next += 1;
        }
    }
    let rivers = island
        .rivers()
        .iter()
        .filter(|r| r.nodes.len() >= 2)
        .map(|river| RiverPolyline {
            join: river
                .join
                .and_then(|index| remap.get(index).copied().flatten()),
            points: river
                .nodes
                .iter()
                .map(|node| (node.position.truncate() * ISLAND_WORLD_METRES).to_array())
                .collect(),
            widths: river
                .target_half_widths(
                    island.options().river_source_width_metres,
                    island.options().river_maximum_width_metres,
                )
                .into_iter()
                .map(|width| width * 2.)
                .collect(),
        })
        .collect();
    TownInput {
        tile_seed,
        sea_level: 0.,
        terrain: HeightGrid {
            origin: [0.; 2],
            spacing: SPACING,
            width: DIMENSION,
            height: DIMENSION,
            heights,
        },
        rivers,
        protected_terrain: island.town_road_protection(reserve_landing),
    }
}

/// Grades the resident terrain before terrain, collider and decoration exports.
///
/// Returns 1 on success, 0 for malformed JSON or null arguments, and -1 if the
/// road network fails geometry checks. A failure leaves the island unchanged.
///
/// # Safety
/// The caller must own exclusive access to a live island and supply a valid
/// NUL-terminated UTF-8 buffer. The native island must be a fresh generated or
/// restored base snapshot.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ApplyCoastalTownRoadsJson(
    handle: *mut c_void,
    json: *const c_char,
) -> i32 {
    unsafe { apply_town_road_json(handle, json, false) }
}

/// Prepare a colony on a private, unmodified island snapshot. Returns one
/// after all checks pass, or zero with a diagnostic in `GetLastCoastalTownError`.
///
/// # Safety
/// The caller must exclusively own the island and pass a valid NUL-terminated
/// UTF-8 request. No pointer is retained beyond this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ApplyColonyVillageJson(handle: *mut c_void, json: *const c_char) -> i32 {
    let (Some(island), false) = (unsafe { handle.cast::<Island>().as_mut() }, json.is_null())
    else {
        error("colony preparation requires a live island and a request");
        return 0;
    };
    let bytes = unsafe { CStr::from_ptr(json) }.to_bytes();
    if bytes.len() > 16 * 1024 * 1024 {
        error("colony preparation request exceeds 16 MiB");
        return 0;
    }
    match serde_json::from_slice::<crate::terrain::ColonyVillage>(bytes)
        .map_err(|reason| reason.to_string())
        .and_then(|site| site.prepare(island))
    {
        Ok(()) => {
            error("");
            1
        }
        Err(reason) => {
            error(&reason);
            0
        }
    }
}

/// Appends a surveyed inland pier village to the resident road surface.
///
/// # Safety
/// The caller must own exclusive access to a live island and supply a valid
/// NUL-terminated UTF-8 buffer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn AppendCoastalPierVillageRoadsJson(
    handle: *mut c_void,
    json: *const c_char,
) -> i32 {
    unsafe { apply_town_road_json(handle, json, true) }
}

unsafe fn apply_town_road_json(handle: *mut c_void, json: *const c_char, extend: bool) -> i32 {
    const MAXIMUM_ROAD_JSON_BYTES: usize = 16 * 1024 * 1024;
    let Some(island) = (unsafe { handle.cast::<Island>().as_mut() }) else {
        error("road grading requires a live exclusively owned island");
        return 0;
    };
    if json.is_null() {
        error("road grading JSON is null");
        return 0;
    }
    let bytes = unsafe { CStr::from_ptr(json) }.to_bytes();
    if bytes.len() > MAXIMUM_ROAD_JSON_BYTES {
        error("road grading JSON exceeds 16 MiB");
        return 0;
    }
    let roads = match serde_json::from_slice::<RoadNetwork>(bytes) {
        Ok(roads) => roads,
        Err(reason) => {
            error(&reason.to_string());
            return 0;
        }
    };
    let result = if extend {
        island.append_pier_village_roads(&roads)
    } else {
        island.apply_town_roads(&roads)
    };
    match result {
        Ok(()) => {
            error("");
            1
        }
        Err(reason) => {
            error(&reason);
            -1
        }
    }
}

/// Caller owns the returned UTF-8 allocation and releases it with `FreeCoastalTownJson`.
/// Resident island access must be exclusive for the duration of the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ExportCoastalTownInputJson(
    handle: *const c_void,
    tile_seed: u64,
) -> *mut c_char {
    unsafe { export_town_terrain(handle, tile_seed, true) }
}

/// Survey a pier village after the pier has been installed. Its separate
/// ramp footprint still reserves the building area, while the road may join it.
///
/// # Safety
/// The caller must hold an exclusive reference to the live island.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ExportCoastalPierVillageInputJson(
    handle: *const c_void,
    tile_seed: u64,
) -> *mut c_char {
    unsafe { export_town_terrain(handle, tile_seed, false) }
}

unsafe fn export_town_terrain(
    handle: *const c_void,
    tile_seed: u64,
    reserve_landing: bool,
) -> *mut c_char {
    let Some(island) = (unsafe { super::island_ref(handle) }) else {
        error("town terrain export requires a live island handle");
        return ptr::null_mut();
    };
    match serde_json::to_string(&terrain_input(island, tile_seed, reserve_landing))
        .and_then(|text| CString::new(text).map_err(serde::ser::Error::custom))
    {
        Ok(text) => {
            error("");
            text.into_raw()
        }
        Err(reason) => {
            error(&reason.to_string());
            ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn FreeCoastalTownJson(json: *mut c_char) {
    if !json.is_null() {
        drop(unsafe { CString::from_raw(json) });
    }
}

/// Return whether this terrain has graded road material weights.
///
/// # Safety
/// A non-null handle must reference a live, shared island.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn HasTerrainRoadCoverage(handle: *const c_void) -> i32 {
    i32::from(
        unsafe { super::island_ref(handle) }
            .is_some_and(|island| island.terrain().has_road_coverage()),
    )
}

/// Mark exported terrain vertices with the road material profile at their XY.
/// The profile ranges from 0 (natural terrain) through 0.5 (paving edge)
/// to 1 (paved core). Dirt shoulders use the base terrain material weights.
///
/// # Safety
/// A non-null handle must reference a live island. The vertex and weight
/// buffers must be valid and disjoint for `vertices.length` elements.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CopyTerrainRoadCoverage(
    handle: *const c_void,
    vertices: super::Vector3ExportArray,
    weights: *mut f32,
) -> i32 {
    unsafe { copy_surface_coverage(handle, vertices, weights, Terrain::road_coverage_at) }
}

/// Sample the shared gravel layer for footpaths and cart ruts.
///
/// # Safety
/// A non-null handle must reference a live island. The vertex and weight
/// buffers must be valid and disjoint for `vertices.length` elements.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CopyTerrainGravelCoverage(
    handle: *const c_void,
    vertices: super::Vector3ExportArray,
    weights: *mut f32,
) -> i32 {
    unsafe {
        copy_surface_coverage(handle, vertices, weights, |terrain, point| {
            terrain
                .cart_track_coverage(point)
                .max(terrain.footpath_coverage_at(point))
        })
    }
}

/// Report whether the terrain has painted ground disturbance.
///
/// # Safety
/// A non-null handle must reference a live, shared island.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn HasTerrainDirtCoverage(handle: *const c_void) -> i32 {
    i32::from(
        unsafe { super::island_ref(handle) }
            .is_some_and(|island| island.terrain().has_ground_disturbance()),
    )
}

/// Sample intentional exposed dirt at the exported vertices.
///
/// # Safety
/// A non-null handle must reference a live island. The vertex and weight
/// buffers must be valid and disjoint for `vertices.length` elements.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CopyTerrainDirtCoverage(
    handle: *const c_void,
    vertices: super::Vector3ExportArray,
    weights: *mut f32,
) -> i32 {
    unsafe { copy_surface_coverage(handle, vertices, weights, Terrain::ground_disturbance_at) }
}

unsafe fn copy_surface_coverage(
    handle: *const c_void,
    vertices: super::Vector3ExportArray,
    weights: *mut f32,
    sample: impl Fn(&Terrain, Vec2) -> f32,
) -> i32 {
    let Some(island) = (unsafe { super::island_ref(handle) }) else {
        return 0;
    };
    if vertices.length <= 0 || vertices.data.is_null() || weights.is_null() {
        return 0;
    }
    let length = usize::try_from(vertices.length).expect("positive vertex count");
    let vertices = unsafe { std::slice::from_raw_parts(vertices.data, length) };
    let weights = unsafe { std::slice::from_raw_parts_mut(weights, length) };
    let terrain = island.terrain();
    for (weight, vertex) in weights.iter_mut().zip(vertices) {
        *weight = sample(terrain, vertex.truncate());
    }
    1
}

#[derive(serde::Deserialize)]
struct TownFootpathRequest {
    feet: Vec<TownStairFoot>,
    foundations: Vec<DecorationClearance>,
}

/// Apply stair footpath paint to existing graded terrain. Returns the number
/// of marked vertices, or -1 for invalid input.
/// # Safety
/// The caller must own exclusive access to a live island and provide a valid,
/// NUL-terminated UTF-8 buffer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn PaintCoastalTownFootpaths(
    handle: *mut c_void,
    json: *const c_char,
) -> i32 {
    let Some(island) = (unsafe { handle.cast::<Island>().as_mut() }) else {
        error("town footpaths require a live exclusively owned island");
        return -1;
    };
    if json.is_null() {
        error("town footpath JSON is null");
        return -1;
    }
    let bytes = unsafe { CStr::from_ptr(json) }.to_bytes();
    let request = (bytes.len() <= 4 * 1024 * 1024)
        .then(|| serde_json::from_slice::<TownFootpathRequest>(bytes).ok())
        .flatten();
    let Some(request) = request else {
        error("invalid town footpath JSON request");
        return -1;
    };
    match island.paint_town_footpaths(&request.feet, &request.foundations) {
        Ok(count) => {
            error("");
            i32::try_from(count).unwrap_or(i32::MAX)
        }
        Err(reason) => {
            error(&reason);
            -1
        }
    }
}

#[derive(serde::Deserialize)]
struct CartTrackRequest {
    exits: Vec<crate::terrain::cart_tracks::CartTrackExit>,
    blockers: Vec<crate::terrain::cart_tracks::CartTrackBlocker>,
    coast_seams: bool,
    #[serde(default)]
    settlement_count: usize,
    settlements: Option<Vec<CartTrackSettlement>>,
    pier: Option<crate::terrain::cart_tracks::CartTrackPier>,
    #[serde(flatten)]
    sign_names: sign_names::NameOptions,
}

#[derive(serde::Deserialize)]
struct CartTrackSettlement {
    kind: String,
    #[serde(default)]
    building_count: usize,
    #[serde(default)]
    centre: Option<Vec<f32>>,
    #[serde(default)]
    river_index: Option<u32>,
}

impl CartTrackSettlement {
    fn centre(&self) -> Option<Vec2> {
        let [x, y] = self.centre.as_deref()? else {
            return None;
        };
        let world = 0. ..=ISLAND_WORLD_METRES;
        (world.contains(x) && world.contains(y)).then_some(Vec2::new(*x, *y))
    }
}

/// Plan tracks after town grading and before terrain and decoration exports.
/// Release the returned report with `FreeCoastalTownJson`.
///
/// # Safety
/// The caller must own a live, exclusively borrowed island and provide a
/// readable NUL-terminated request.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn PrepareCoastalCartTracks(
    handle: *mut c_void,
    json: *const c_char,
) -> *mut c_char {
    let (Some(island), false) = (unsafe { handle.cast::<Island>().as_mut() }, json.is_null())
    else {
        error("cart-track preparation requires a live island and a request");
        return ptr::null_mut();
    };
    let bytes = unsafe { CStr::from_ptr(json) }.to_bytes();
    let request = (bytes.len() <= 4 * 1024 * 1024)
        .then(|| serde_json::from_slice::<CartTrackRequest>(bytes).ok())
        .flatten();
    let Some(request) = request else {
        error("invalid cart-track JSON request");
        return ptr::null_mut();
    };
    if request.settlement_count > 512
        || request
            .settlements
            .as_ref()
            .is_some_and(|sites| sites.len() != request.settlement_count)
        // A single graded strip can now contribute departures at both ends.
        || request.exits.len() > crate::roads::MAX_ROAD_EDGES * 2
        || request.blockers.len() > 4096
        || request.exits.iter().any(|exit| {
            exit.settlement_index > 512
                || !exit
                    .position
                    .iter()
                    .chain(&exit.direction)
                    .all(|value| value.is_finite())
                || exit.position[..2]
                    .iter()
                    .any(|v| !(0.0..=ISLAND_WORLD_METRES).contains(v))
                || !(0.1..=50.).contains(&exit.half_width)
                || (Vec2::from_array(exit.direction).length_squared() - 1.).abs() > 0.01
        })
        || request
            .blockers
            .iter()
            .any(|blocker| blocker.validate().is_err())
    {
        error("cart-track exits or blockers exceed routing limits");
        return ptr::null_mut();
    }
    if let Some(pier) = &request.pier
        && let Err(reason) = pier.validate()
    {
        error(&reason);
        return ptr::null_mut();
    }
    let capital = match &request.settlements {
        Some(sites) => sites.iter().position(|site| site.kind == "capital"),
        None if request.settlement_count > 0 => Some(0),
        None => request.exits.iter().map(|exit| exit.settlement_index).min(),
    };
    let mut centres: Vec<_> = request
        .settlements
        .iter()
        .flatten()
        .map(CartTrackSettlement::centre)
        .collect();
    centres.resize(request.settlement_count, None);
    let villages: Vec<_> = request
        .pier
        .iter()
        .zip(request.settlements.iter())
        .flat_map(|(_, sites)| sites.iter().enumerate())
        .filter_map(|(index, site)| {
            (site.kind == "village" && site.building_count > 0).then_some(index)
        })
        .collect();
    let name_seed = island.seed();
    let report = island
        .prepare_cart_tracks(
            &request.exits,
            &request.blockers,
            request.coast_seams,
            capital,
            &centres,
            request.pier.map(|pier| (pier, villages.as_slice())),
        )
        .and_then(|report| sign_names::serialize_report(report, &request, name_seed))
        .and_then(|json| CString::new(json).map_err(|err| err.to_string()));
    match report {
        Ok(json) => {
            error("");
            json.into_raw()
        }
        Err(reason) => {
            error(&reason);
            ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn HasTerrainCartTracks(handle: *const c_void) -> i32 {
    i32::from(
        unsafe { super::island_ref(handle) }
            .is_some_and(|island| island.terrain().has_cart_tracks()),
    )
}

/// Sample the two wheel ruts for exported terrain vertices.
///
/// # Safety
/// The live island and vertex array are shared. The caller gives writable
/// output storage for every vertex, disjoint from the vertex array.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CopyTerrainCartTrackCoverage(
    handle: *const c_void,
    vertices: super::Vector3ExportArray,
    weights: *mut f32,
) -> i32 {
    unsafe { copy_surface_coverage(handle, vertices, weights, Terrain::cart_track_coverage) }
}

/// Applies clearance once to a fresh or cached pre-clearance island. Returns
/// one on success; invalid JSON never partially modifies the island.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SetCoastalTownClearanceJson(
    handle: *mut c_void,
    json: *const c_char,
) -> i32 {
    let Some(island) = (unsafe { handle.cast::<Island>().as_mut() }) else {
        error("town clearance requires a live exclusively owned island");
        return 0;
    };
    if json.is_null() {
        error("town clearance JSON is null");
        return 0;
    }
    let result = (unsafe { CStr::from_ptr(json) })
        .to_str()
        .map_err(|reason| reason.to_string())
        .and_then(|text| {
            serde_json::from_str::<Vec<DecorationClearance>>(text)
                .map_err(|reason| reason.to_string())
        })
        .and_then(|areas| island.clear_settlement_ground(&areas));
    match result {
        Ok(_) => {
            error("");
            1
        }
        Err(reason) => {
            error(&reason);
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gravel_export_keeps_stair_paint_after_harbour_and_village_refinement() {
        use crate::roads::{RoadStation, RoadStrip};

        let mut island = Island::shallow_harbour_fixture();
        let road = RoadNetwork {
            strips: vec![RoadStrip {
                source: 0,
                start: 0,
                end: 1,
                half_width: 2.,
                stations: [1_265., 1_335.]
                    .map(|x| RoadStation {
                        point: Vec2::new(x, 700.),
                        height: 4.5,
                    })
                    .to_vec(),
            }],
            junctions: Vec::new(),
            shoulder: 2.,
        };
        island.apply_town_roads(&road).unwrap();
        let foot = TownStairFoot {
            position: [1_300., 706.],
            house: [1_300., 710.],
        };
        assert!(island.paint_town_footpaths(&[foot], &[]).unwrap() > 0);
        let terrain = island.terrain();
        let old_count = terrain.vertex_count();
        let painted = terrain
            .vertices()
            .iter()
            .position(|vertex| terrain.footpath_coverage_at(vertex.truncate()) > 0.98)
            .unwrap();

        let harbour = island
            .prepare_coastal_harbour(Vec2::new(1_000., 650.), &[])
            .unwrap()
            .expect("shallow coast has a harbour");
        assert!(
            !harbour.access_connected,
            "the road is beyond pier access range"
        );

        let annex = RoadNetwork {
            strips: vec![RoadStrip {
                stations: [900., 960.]
                    .map(|x| RoadStation {
                        point: Vec2::new(x, 900.),
                        height: 22.5,
                    })
                    .to_vec(),
                ..road.strips[0].clone()
            }],
            ..RoadNetwork::default()
        };
        let json = CString::new(serde_json::to_string(&annex).unwrap()).unwrap();
        let handle = (&raw mut island).cast();
        assert_eq!(
            unsafe { AppendCoastalPierVillageRoadsJson(handle, json.as_ptr()) },
            1
        );
        let terrain = island.terrain();
        for point in [Vec2::new(1300., 700.), Vec2::new(930., 900.)] {
            assert!(terrain.road_coverage_at(point / ISLAND_WORLD_METRES) > 0.98);
        }
        assert_eq!(
            unsafe { AppendCoastalPierVillageRoadsJson(handle, json.as_ptr()) },
            -1
        );

        let vertices = island.terrain().vertices();
        assert!(vertices.len() > old_count);
        let mut weights = vec![f32::NAN; vertices.len()];
        let export = super::super::Vector3ExportArray {
            data: vertices.as_ptr(),
            length: i32::try_from(vertices.len()).unwrap(),
        };
        // The handle and both disjoint buffers remain live for this call.
        assert_eq!(
            unsafe {
                CopyTerrainGravelCoverage((&raw const island).cast(), export, weights.as_mut_ptr())
            },
            1,
        );
        assert!(weights.iter().all(|weight| (0. ..=1.).contains(weight)));
        assert!(weights[painted] > 0.98);
        assert!(weights.last().unwrap().abs() < f32::EPSILON);
    }

    #[test]
    fn invalid_clearance_does_not_modify_an_island() {
        let mut island = Island::shared_forest_fixture(crate::ForestOptions::default());
        let before = island.clone();
        let json = CString::new("[{\"centre\":[0,0],\"half_extents\":[-1,2],\"yaw\":0}]").unwrap();
        assert_eq!(
            unsafe { SetCoastalTownClearanceJson((&raw mut island).cast(), json.as_ptr()) },
            0
        );
        assert!(
            island == before,
            "invalid clearance must not mutate the island"
        );
        assert_eq!(GetCoastalTownApiVersion(), 3);
    }

    #[test]
    fn road_boundary_distinguishes_protocol_rejection_and_no_op() {
        let mut island = Island::shared_forest_fixture(crate::ForestOptions::default());
        let before = island.clone();
        let handle = (&raw mut island).cast();
        let empty = c"{\"strips\":[],\"junctions\":[],\"shoulder\":0}";
        let invalid = c"{\"strips\":[],\"junctions\":[],\"shoulder\":-2}";
        assert_eq!(
            unsafe { ApplyCoastalTownRoadsJson(handle, c"[]".as_ptr()) },
            0
        );
        assert_eq!(
            unsafe { ApplyCoastalTownRoadsJson(handle, invalid.as_ptr()) },
            -1
        );
        assert_eq!(
            unsafe { ApplyCoastalTownRoadsJson(handle, empty.as_ptr()) },
            1
        );
        assert!(island == before);
    }
}
