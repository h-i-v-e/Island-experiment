//! Native JSON export for a pier and its breakwater on a resident coastal section.

use super::{Island, c_char, c_void, coastal_bridges::MeshPayload, coastal_town::error};
use crate::{
    DecorationClearance, ISLAND_WORLD_METRES, Vec2, Vec3,
    piers::{PierBerth, PierLayout, PierPropPoint},
    roads::RoadNetwork,
    terrain::town_pier::CapitalPier,
};
use serde::{Deserialize, Serialize};
use std::{
    ffi::{CStr, CString},
    ptr,
};

#[derive(Deserialize)]
struct Request {
    centre: Vec2,
    mouth: Option<Vec2>,
    #[serde(default)]
    blockers: Vec<DecorationClearance>,
    #[serde(default)]
    seed: u64,
    #[serde(default)]
    harbour: bool,
    #[serde(default)]
    sheltered_only: bool,
}

#[derive(Serialize)]
struct Report<'a> {
    pier: Option<PreparedPier<'a>>,
    reason: &'static str,
}

#[derive(Serialize)]
struct PreparedPier<'a> {
    id: String,
    start: Vec3,
    end: Vec3,
    warehouse_position: Vec3,
    lighthouse_position: Vec3,
    lighthouse_facing: Vec2,
    deck_height: f32,
    width: f32,
    berth_side: f32,
    berth: Berth<'a>,
    clearance: DecorationClearance,
    access_connected: bool,
    timber: MeshPayload<'a>,
    stone: MeshPayload<'a>,
    metal: MeshPayload<'a>,
    coarse_timber: MeshPayload<'a>,
    coarse_stone: MeshPayload<'a>,
    collision: MeshPayload<'a>,
    navigation: MeshPayload<'a>,
    prop_points: &'a [PierPropPoint],
    wall: MeshPayload<'a>,
}

// Flatten the explicitly shared layout without depending on its binary layout.
#[derive(Serialize)]
struct Berth<'a> {
    position: &'a Vec3,
    approach: &'a Vec3,
    heading: &'a Vec2,
    min_depth: f32,
    length: f32,
    width: f32,
    #[serde(skip_serializing_if = "<[f32]>::is_empty")]
    channel_waypoints: &'a [f32],
}

impl<'a> Berth<'a> {
    fn new(berth: &'a PierBerth, channel_waypoints: &'a [f32]) -> Self {
        Self {
            position: &berth.position,
            approach: &berth.approach,
            heading: &berth.heading,
            min_depth: berth.min_depth,
            length: berth.length,
            width: berth.width,
            channel_waypoints,
        }
    }
}

impl<'a> PreparedPier<'a> {
    fn new(pier: &'a CapitalPier, seed: u64) -> Self {
        let layout = &pier.layout;
        let meshes = &pier.meshes;
        let key = u64::from(layout.shore.x.to_bits()) << 32 | u64::from(layout.shore.y.to_bits());
        Self {
            id: format!("capital-pier-{:016x}", key ^ seed),
            start: layout.quay_road(),
            warehouse_position: layout.warehouse_position(),
            lighthouse_position: pier.lighthouse.position,
            lighthouse_facing: pier.lighthouse.facing,
            end: layout.end.extend(layout.deck_height),
            deck_height: layout.deck_height,
            width: layout.width,
            berth_side: layout.berth_side,
            berth: Berth::new(&layout.berth, &pier.channel_waypoints),
            clearance: pier.clearance,
            access_connected: pier.access_connected,
            timber: MeshPayload::from(&meshes.timber),
            stone: MeshPayload::from(&meshes.stone),
            metal: MeshPayload::from(&meshes.metal),
            coarse_timber: MeshPayload::from(&meshes.coarse_timber),
            coarse_stone: MeshPayload::from(&meshes.coarse_stone),
            collision: MeshPayload::from(&meshes.collision),
            navigation: MeshPayload::from(&meshes.navigation),
            prop_points: &meshes.prop_points,
            wall: MeshPayload::from(&pier.wall),
        }
    }
}

/// Prepare the capital pier. The caller owns the returned JSON and frees it
/// with `FreeCoastalTownJson`.
///
/// # Safety
/// The handle must reference a live island exclusively borrowed for the call.
/// The request must be a readable NUL-terminated UTF-8 buffer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn PrepareCoastalCapitalPier(
    handle: *mut c_void,
    json: *const c_char,
) -> *mut c_char {
    unsafe { prepare_pier(handle, json, false) }
}

/// Prepare a pier on the section's open-ocean coast, optionally inside a dredged harbour.
/// Release the returned JSON with `FreeCoastalTownJson`.
///
/// # Safety
/// The handle must reference a live island exclusively borrowed for the call.
/// The request must be a readable NUL-terminated UTF-8 buffer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn PrepareCoastalFallbackPier(
    handle: *mut c_void,
    json: *const c_char,
) -> *mut c_char {
    unsafe { prepare_pier(handle, json, true) }
}

/// Connect an already installed starting pier to the finished town roads.
/// Returns 1 for a connected landing, 0 when there is no route, and -1 on error.
///
/// # Safety
/// The handle must reference an exclusively borrowed island. The request is a
/// readable NUL-terminated UTF-8 buffer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ConnectStartingHarbourAccess(
    handle: *mut c_void,
    json: *const c_char,
) -> i32 {
    let (Some(island), false) = (unsafe { handle.cast::<Island>().as_mut() }, json.is_null())
    else {
        error("starting harbour access needs a live island and a request");
        return -1;
    };
    let bytes = unsafe { CStr::from_ptr(json) }.to_bytes();
    let connect = |island: &mut Island| -> Result<bool, String> {
        if bytes.len() > 4 * 1024 * 1024 {
            return Err("pier access request exceeds 4 MiB".into());
        }
        let request: Request =
            serde_json::from_slice(bytes).map_err(|reason| reason.to_string())?;
        if !request.harbour || request.blockers.len() > 8192 {
            return Err("invalid starting harbour access request".into());
        }
        request
            .blockers
            .iter()
            .try_for_each(DecorationClearance::validate)?;
        Ok(island.connect_starting_harbour_access(&request.blockers))
    };
    match connect(island) {
        Ok(connected) => {
            error("");
            i32::from(connected)
        }
        Err(reason) => {
            error(&reason);
            -1
        }
    }
}

unsafe fn prepare_pier(handle: *mut c_void, json: *const c_char, whole_coast: bool) -> *mut c_char {
    let (Some(island), false) = (unsafe { handle.cast::<Island>().as_mut() }, json.is_null())
    else {
        error("pier preparation needs a live island and a request");
        return ptr::null_mut();
    };
    let bytes = unsafe { CStr::from_ptr(json) }.to_bytes();
    let result = prepare_report(island, bytes, whole_coast);
    match result {
        Ok(report) => {
            error("");
            report.into_raw()
        }
        Err(reason) => {
            error(&reason);
            ptr::null_mut()
        }
    }
}

fn prepare_report(island: &mut Island, bytes: &[u8], whole_coast: bool) -> Result<CString, String> {
    if bytes.len() > 4 * 1024 * 1024 {
        return Err("pier request exceeds 4 MiB".into());
    }
    let request: Request = serde_json::from_slice(bytes).map_err(|reason| reason.to_string())?;
    let inside = |point: Vec2| {
        point.cmpge(Vec2::ZERO).all() && point.cmple(Vec2::splat(ISLAND_WORLD_METRES)).all()
    };
    if !inside(request.centre)
        || request.mouth.is_some_and(|point| !inside(point))
        || request.blockers.len() > 8192
        || (request.harbour && !whole_coast)
        || (request.sheltered_only && !request.harbour)
    {
        return Err("invalid pier location, blocker count or harbour request".into());
    }
    request
        .blockers
        .iter()
        .try_for_each(DecorationClearance::validate)?;

    let pier = if request.sheltered_only {
        island.prepare_sheltered_harbour(request.centre, &request.blockers)?
    } else if request.harbour {
        island.prepare_coastal_harbour(request.centre, &request.blockers)?
    } else if whole_coast {
        island.prepare_coastal_fallback_pier(request.centre, &request.blockers)?
    } else {
        island.prepare_capital_pier(request.centre, request.mouth, &request.blockers)?
    };
    let report = Report {
        reason: match &pier {
            None if request.harbour => "no_usable_explorer_harbour",
            None => "no_usable_explorer_berth",
            Some(pier) if !pier.access_connected => "no_walkable_road_approach",
            Some(_) => "",
        },
        pier: pier
            .as_ref()
            .map(|pier| PreparedPier::new(pier, request.seed)),
    };
    let json = serde_json::to_string(&report).map_err(|reason| reason.to_string())?;
    CString::new(json).map_err(|reason| reason.to_string())
}

/// Survey exact terrain before grading. Release the returned JSON with `FreeCoastalTownJson`.
///
/// # Safety
/// The handle must reference a live island for the duration of this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SurveyCoastalCapitalPiers(
    handle: *const c_void,
    mouth_x: f32,
    mouth_y: f32,
) -> *mut c_char {
    let Some(island) = (unsafe { super::island_ref(handle) }) else {
        error("capital pier survey requires a live island");
        return ptr::null_mut();
    };
    let mouth = Vec2::new(mouth_x, mouth_y);
    let mut layouts = island.survey_capital_piers(mouth, Some(mouth), &[], 16);
    // The road planner targets the landward edge of the paved yard.
    for layout in &mut layouts {
        layout.start = layout.quay_road();
    }
    export_json(&layouts)
}

/// Build the selected surveyed pier against the finished paved approach.
///
/// # Safety
/// The handle must reference a live island exclusively borrowed for the call.
/// The layout JSON must be readable and NUL-terminated.
/// Release the returned JSON with `FreeCoastalTownJson`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ExportPavedCapitalPier(
    handle: *mut c_void,
    json: *const c_char,
    seed: u64,
) -> *mut c_char {
    let (Some(island), false) = (unsafe { handle.cast::<Island>().as_mut() }, json.is_null())
    else {
        error("paved pier export requires a live island and surveyed layout");
        return ptr::null_mut();
    };
    let layout: PierLayout =
        match serde_json::from_slice(unsafe { CStr::from_ptr(json) }.to_bytes()) {
            Ok(layout) => layout,
            Err(reason) => {
                error(&reason.to_string());
                return ptr::null_mut();
            }
        };
    let pier = island.paved_capital_pier(layout);
    let reason = if pier.is_some() {
        ""
    } else {
        "no_paved_road_approach_or_breakwater"
    };
    export_json(&Report {
        pier: pier.as_ref().map(|pier| PreparedPier::new(pier, seed)),
        reason,
    })
}

/// Installs a proposed town grade and the pier that uses it together.
/// Returns 1 on success, -1 when the candidate cannot be built, and 0 on invalid input.
/// Free a successful report with `FreeCoastalTownJson`.
///
/// # Safety
/// The island must be exclusively borrowed; both inputs must be NUL-terminated,
/// and the report must point to a writable output slot.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CommitCoastalTownHarbour(
    handle: *mut c_void,
    roads_json: *const c_char,
    layout_json: *const c_char,
    seed: u64,
    report: *mut *mut c_char,
) -> i32 {
    let Some(report) = (unsafe { report.as_mut() }) else {
        error("town harbour requires a report output");
        return 0;
    };
    *report = ptr::null_mut();
    let (Some(island), false, false) = (
        unsafe { handle.cast::<Island>().as_mut() },
        roads_json.is_null(),
        layout_json.is_null(),
    ) else {
        error("town harbour requires a live island, roads and a surveyed layout");
        return 0;
    };
    let roads_bytes = unsafe { CStr::from_ptr(roads_json) }.to_bytes();
    let layout_bytes = unsafe { CStr::from_ptr(layout_json) }.to_bytes();
    if roads_bytes.len() > 16 * 1024 * 1024 || layout_bytes.len() > 64 * 1024 {
        error("town harbour request exceeds its size limit");
        return 0;
    }
    let roads = match serde_json::from_slice::<RoadNetwork>(roads_bytes) {
        Ok(roads) => roads,
        Err(reason) => {
            error(&reason.to_string());
            return 0;
        }
    };
    let layout = match serde_json::from_slice::<PierLayout>(layout_bytes) {
        Ok(layout) => layout,
        Err(reason) => {
            error(&reason.to_string());
            return 0;
        }
    };
    match island
        .with_town_road_candidate(&roads, |candidate| Ok(candidate.paved_capital_pier(layout)))
    {
        Ok(Some(pier)) => {
            *report = export_json(&Report {
                pier: Some(PreparedPier::new(&pier, seed)),
                reason: "",
            });
            i32::from(!report.is_null())
        }
        Ok(None) => {
            error("the proposed pier and its channel do not fit the graded town");
            -1
        }
        Err(reason) => {
            error(&reason);
            -1
        }
    }
}

fn export_json(value: &impl Serialize) -> *mut c_char {
    match serde_json::to_string(value)
        .and_then(|json| CString::new(json).map_err(serde::ser::Error::custom))
    {
        Ok(json) => {
            error("");
            json.into_raw()
        }
        Err(reason) => {
            error(&reason.to_string());
            ptr::null_mut()
        }
    }
}
