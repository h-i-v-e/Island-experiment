//! Owned C boundary. Generation remains available through the pure Rust API.
#[cfg(test)]
mod colony_tests;
mod export;
use crate::town::{ClearanceRect, PreparedPierLanding, TownInput, TownRecipe};
use serde::Deserialize;
use std::{
    cell::RefCell,
    ffi::{CStr, CString, c_char, c_void},
    path::Path,
    ptr,
    sync::OnceLock,
};

thread_local! { static LAST_ERROR: RefCell<CString> = RefCell::new(CString::default()); }
struct TownHandle {
    json: CString,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    recipe: serde_json::Value,
    village: Option<serde_json::Value>,
    input: TownInput,
    #[serde(default)]
    pier_candidates: Vec<motu::piers::PierLayout>,
    #[serde(default)]
    pier_exclusions: PierExclusions,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PierVillageRequest {
    recipe: serde_json::Value,
    input: TownInput,
    landing: [f32; 2],
    reservations: Vec<ClearanceRect>,
    pier_clearance: Option<ClearanceRect>,
    pier_road: Option<PreparedPierLanding>,
    #[serde(default)]
    roads_enabled: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ColonyVillageRequest {
    recipe: serde_json::Value,
    input: TownInput,
    flag: [f32; 2],
    #[serde(default)]
    reservations: Vec<ClearanceRect>,
}

#[derive(Default, Deserialize)]
struct PierExclusions {
    landings: Vec<RejectedLanding>,
}

#[derive(Deserialize)]
struct RejectedLanding {
    start: [f32; 3],
}

fn error(message: &str) {
    LAST_ERROR.with(|cell| {
        *cell.borrow_mut() = CString::new(message.replace('\0', " ")).expect("NUL removed");
    });
}

fn generate(request: &str, base: &Path, parallel_builds: bool) -> Result<CString, String> {
    let mut request: Request = serde_json::from_str(request).map_err(|e| e.to_string())?;
    let capital = parse_recipe(request.recipe)?;
    let village = request
        .village
        .map(parse_recipe)
        .transpose()
        .map_err(|error| format!("village recipe: {error}"))?;
    if request.pier_candidates.len() > 16 || request.pier_exclusions.landings.len() > 16 {
        return Err("at most 16 surveyed pier candidates or exclusions are supported".into());
    }
    request.pier_candidates.retain(|candidate| {
        !request.pier_exclusions.landings.iter().any(|landing| {
            let [x, y, _] = landing.start;
            // Grading can change the Z of the landing. Match the horizontal position.
            motu::Vec2::new(x, y).distance_squared(candidate.start.truncate()) < 0.01_f32.powi(2)
        })
    });
    let output = crate::town::generate_with_piers(
        &capital,
        village.as_ref(),
        &request.input,
        &request.pier_candidates,
        base,
        &|| false,
        parallel_builds,
    )
    .map_err(|e| e.to_string())?;
    CString::new(export::encode(&output)?).map_err(|e| e.to_string())
}

fn generate_pier_village(request: &str, base: &Path) -> Result<CString, String> {
    let mut request: PierVillageRequest =
        serde_json::from_str(request).map_err(|e| e.to_string())?;
    let recipe = parse_recipe(request.recipe)?;
    request.reservations.extend(request.pier_clearance);
    request.input.disable_bridges = true;
    let output = crate::town::generate_pier_village(
        &recipe,
        &request.input,
        request.landing,
        request.pier_road,
        request.roads_enabled,
        &request.reservations,
        base,
    )
    .map_err(|e| e.to_string())?;
    CString::new(export::encode(&output)?).map_err(|e| e.to_string())
}

fn generate_colony_village(request: &str, base: &Path) -> Result<CString, String> {
    let mut request: ColonyVillageRequest =
        serde_json::from_str(request).map_err(|e| e.to_string())?;
    let recipe = parse_recipe(request.recipe)?;
    request.input.disable_bridges = true;
    let output = crate::town::generate_colony_village(
        &recipe,
        &request.input,
        request.flag,
        request.reservations,
        base,
    )
    .map_err(|e| e.to_string())?;
    CString::new(export::encode(&output)?).map_err(|e| e.to_string())
}

/// Get the selected outlet before grading roads or generating building prototypes.
///
/// # Safety
/// The input must be NUL-terminated UTF-8 and the output writable for two floats.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn FindMotuCapitalMouth(
    input: *const c_char,
    multiple: u8,
    position: *mut [f32; 2],
) -> i32 {
    let (false, Some(position)) = (input.is_null(), unsafe { position.as_mut() }) else {
        error("capital outlet query needs town terrain and an output position");
        return -1;
    };
    let result = serde_json::from_slice(unsafe { CStr::from_ptr(input) }.to_bytes())
        .map_err(|reason| reason.to_string())
        .and_then(|input| {
            crate::town::capital_mouth(&input, multiple != 0).map_err(|e| e.to_string())
        });
    match result {
        Ok(Some(mouth)) => {
            *position = mouth.position;
            1
        }
        Ok(None) => 0,
        Err(reason) => {
            error(&reason);
            -1
        }
    }
}

fn parse_recipe(mut recipe: serde_json::Value) -> Result<TownRecipe, String> {
    if let Some(entries) = recipe
        .get_mut("catalogue")
        .and_then(serde_json::Value::as_array_mut)
    {
        for entry in entries {
            if let Some(text) = entry
                .get("building_json")
                .and_then(serde_json::Value::as_str)
            {
                let building: serde_json::Value =
                    serde_json::from_str(text).map_err(|e| format!("building_json: {e}"))?;
                entry
                    .as_object_mut()
                    .expect("entry with field is an object")
                    .remove("building_json");
                entry["building"] = building;
            }
        }
    }
    serde_json::from_value(recipe).map_err(|e| e.to_string())
}

#[unsafe(no_mangle)]
pub extern "C" fn GetMotuTownApiVersion() -> u32 {
    3
}
#[unsafe(no_mangle)]
pub extern "C" fn GetLastMotuTownError() -> *const c_char {
    LAST_ERROR.with(|cell| cell.borrow().as_ptr())
}

/// The default church's exterior stone maps and weathering, shared by bridges.
/// The returned UTF-8 string is borrowed for the lifetime of the library.
#[unsafe(no_mangle)]
pub extern "C" fn ExportMotuChurchStoneJson() -> *const c_char {
    static STONE: OnceLock<Result<CString, String>> = OnceLock::new();
    cached_json(&STONE, export::church_stone)
}

/// Shared warehouse and lighthouse prototypes, in that order. The UTF-8 string
/// is borrowed until the library unloads. On failure see `GetLastMotuTownError`.
#[unsafe(no_mangle)]
pub extern "C" fn ExportMotuHarbourBuildingsJson() -> *const c_char {
    static BUILDINGS: OnceLock<Result<CString, String>> = OnceLock::new();
    cached_json(&BUILDINGS, export::harbour_buildings)
}

fn cached_json(
    cache: &'static OnceLock<Result<CString, String>>,
    build: fn() -> Result<String, String>,
) -> *const c_char {
    match cache.get_or_init(|| {
        let json = std::panic::catch_unwind(build).map_err(|_| "building export panicked")??;
        CString::new(json).map_err(|reason| reason.to_string())
    }) {
        Ok(json) => json.as_ptr(),
        Err(reason) => {
            error(reason);
            ptr::null()
        }
    }
}

/// Borrows UTF-8 strings for this call; owns all output until `DestroyMotuTown`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateMotuTown(
    request: *const c_char,
    base: *const c_char,
) -> *mut c_void {
    unsafe {
        create_motu_town(request, base, |request, base| {
            generate(request, base, false)
        })
    }
}

/// Builds the requested street-ring prototypes in parallel for a foreground load.
///
/// # Safety
/// The request and optional base path must point to readable NUL-terminated UTF-8 strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateMotuTownForeground(
    request: *const c_char,
    base: *const c_char,
) -> *mut c_void {
    unsafe { create_motu_town(request, base, |request, base| generate(request, base, true)) }
}

/// Builds a village beside a surveyed pier landing.
///
/// # Safety
/// The request and optional base path must point to readable NUL-terminated UTF-8 strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateMotuPierVillage(
    request: *const c_char,
    base: *const c_char,
) -> *mut c_void {
    unsafe { create_motu_town(request, base, generate_pier_village) }
}

/// Fit an inland village around a fixed flag in native XY metres. Invalid sites
/// return null with a diagnostic. Release successful handles with `DestroyMotuTown`.
///
/// # Safety
/// The request and optional base path must point to readable NUL-terminated UTF-8 strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateMotuColonyVillage(
    request: *const c_char,
    base: *const c_char,
) -> *mut c_void {
    unsafe { create_motu_town(request, base, generate_colony_village) }
}

unsafe fn create_motu_town(
    request: *const c_char,
    base: *const c_char,
    build: fn(&str, &Path) -> Result<CString, String>,
) -> *mut c_void {
    if request.is_null() {
        error("town request is null");
        return ptr::null_mut();
    }
    let result = std::panic::catch_unwind(|| {
        let request = unsafe { CStr::from_ptr(request) }
            .to_str()
            .map_err(|e| e.to_string())?;
        if request.len() > 256 * 1024 * 1024 {
            return Err("town request exceeds 256MiB".into());
        }
        let base = if base.is_null() {
            "."
        } else {
            unsafe { CStr::from_ptr(base) }
                .to_str()
                .map_err(|e| e.to_string())?
        };
        build(request, Path::new(if base.is_empty() { "." } else { base }))
    });
    match result {
        Ok(Ok(json)) => {
            error("");
            Box::into_raw(Box::new(TownHandle { json })).cast()
        }
        Ok(Err(reason)) => {
            error(&reason);
            ptr::null_mut()
        }
        Err(_) => {
            error("town generation panicked");
            ptr::null_mut()
        }
    }
}

/// Borrowed pointer remains valid until this town handle is destroyed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ExportMotuTownJson(handle: *const c_void) -> *const c_char {
    unsafe { handle.cast::<TownHandle>().as_ref() }.map_or(ptr::null(), |town| town.json.as_ptr())
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn DestroyMotuTown(handle: *mut c_void) {
    if !handle.is_null() {
        drop(unsafe { Box::from_raw(handle.cast::<TownHandle>()) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_harbour_shells_keep_operable_gates_floors_and_lantern_glass() {
        use crate::{MaterialSlot, collision::BoxCollider};

        // Skip the large vertex and image buffers while checking the Unity contract.
        #[derive(Deserialize)]
        struct Package {
            prototypes: [Building; 2],
        }
        #[derive(Deserialize)]
        struct Building {
            entry_id: String,
            lods: [Lod; 3],
            materials: Vec<Material>,
            doors: Vec<Door>,
            decoration_anchors: Vec<Anchor>,
            colliders: Vec<BoxCollider>,
            support_colliders: Vec<BoxCollider>,
        }
        #[derive(Deserialize)]
        struct Anchor {
            id: String,
            label: String,
        }
        #[derive(Deserialize)]
        struct Lod {
            parts: Vec<Part>,
        }
        #[derive(Deserialize)]
        struct Part {
            material: MaterialSlot,
        }
        #[derive(Deserialize)]
        struct Material {
            slot: MaterialSlot,
            size: u32,
        }
        #[derive(Deserialize)]
        struct Door {
            exterior: bool,
            swing_angle: f32,
        }

        let address = ExportMotuHarbourBuildingsJson();
        assert!(!address.is_null(), "{:?}", unsafe {
            CStr::from_ptr(GetLastMotuTownError())
        });
        assert_eq!(address, ExportMotuHarbourBuildingsJson());
        let bytes = unsafe { CStr::from_ptr(address) }.to_bytes();
        let [warehouse, tower] = serde_json::from_slice::<Package>(bytes).unwrap().prototypes;
        assert_eq!(warehouse.entry_id, "dockyard-warehouse");
        assert!(
            warehouse
                .decoration_anchors
                .iter()
                .all(|a| a.label != "wall.sign")
        );
        assert!(
            warehouse
                .decoration_anchors
                .iter()
                .any(|a| a.id == "clerk-desk")
        );
        assert_eq!(tower.entry_id, "harbour-lighthouse");
        for building in [&warehouse, &tower] {
            assert!(!building.colliders.is_empty());
            for lod in &building.lods {
                assert!(!lod.parts.is_empty());
                for part in &lod.parts {
                    assert!(!part.material.is_foundation());
                    assert!(
                        part.material == MaterialSlot::Atlas
                            || building.materials.iter().any(|m| m.slot == part.material)
                    );
                }
            }
        }
        for slot in [MaterialSlot::Wall, MaterialSlot::Door] {
            assert!(
                warehouse
                    .materials
                    .iter()
                    .any(|m| m.slot == slot && m.size > 0)
            );
        }
        assert!(warehouse.colliders.iter().all(|b| b.min[2] >= -0.25));
        assert!(warehouse.colliders.len() + warehouse.support_colliders.len() < 500);
        assert!(
            warehouse
                .support_colliders
                .iter()
                .all(|b| !warehouse.colliders.contains(b))
        );
        assert_eq!(
            warehouse
                .colliders
                .iter()
                .filter(|b| b.min[2] < 0. && b.max[2].abs() < 0.001)
                .count(),
            2
        );
        assert!(
            warehouse
                .support_colliders
                .iter()
                .any(|b| (0.1..3.).contains(&b.max[2]))
        );
        let gates = warehouse
            .doors
            .iter()
            .filter(|d| d.exterior && d.swing_angle.abs() > 0.);
        assert!(gates.count() >= 8);
        assert!(tower.doors.is_empty());
        for lod in &tower.lods {
            assert!(lod.parts.iter().any(|p| p.material == MaterialSlot::Glass));
        }
    }

    #[test]
    fn null_and_invalid_native_requests_report_errors() {
        assert_eq!(GetMotuTownApiVersion(), 3);
        assert!(unsafe { CreateMotuTown(ptr::null(), ptr::null()) }.is_null());
        let request = CString::new("{}").unwrap();
        assert!(unsafe { CreateMotuTown(request.as_ptr(), ptr::null()) }.is_null());
        assert!(
            !unsafe { CStr::from_ptr(GetLastMotuTownError()) }
                .to_bytes()
                .is_empty()
        );
        assert!(unsafe { ExportMotuTownJson(ptr::null()) }.is_null());
        unsafe {
            DestroyMotuTown(ptr::null_mut());
        }
    }

    #[test]
    fn foreground_town_matches_serial_street_layout_and_meshes() {
        let mut first = crate::BuildingRecipe::hut();
        first.atlas_size = 128;
        let mut second = first.clone();
        second.width += 2.;
        let heights: Vec<_> = (0..201)
            .flat_map(|y| {
                (0..201).map(move |x| {
                    if (99..=101).contains(&x) && y < 50 {
                        -1.
                    } else {
                        6.
                    }
                })
            })
            .collect();
        let request = serde_json::json!({
            "recipe": {
                "schema_version": 1,
                "settings": {"roads": crate::town::TownRoadSettings::default()},
                "catalogue": [
                    {"id":"cottage","building_json":serde_json::to_string(&first).unwrap(),
                     "min_count":3,"max_count":3,"placement":"other"},
                    {"id":"hall","building_json":serde_json::to_string(&second).unwrap(),
                     "min_count":1,"max_count":1,"placement":"centre"}
                ]
            },
            "input":{"tile_seed":543,"sea_level":0,
                "terrain":{"origin":[-200,-100],"spacing":2,"width":201,"height":201,"heights":heights},
                "rivers":[{"points":[[0,150],[0,-5]],"widths":[4,6]}]}
        })
        .to_string();
        let serial = generate(&request, Path::new("."), false).unwrap();
        let parallel = generate(&request, Path::new("."), true).unwrap();
        let output: serde_json::Value = serde_json::from_slice(serial.to_bytes()).unwrap();
        assert_eq!(output["instances"].as_array().unwrap().len(), 4);
        assert_eq!(output["prototypes"].as_array().unwrap().len(), 2);
        assert!(output["road_count"].as_u64().unwrap() > 0);
        assert!(serial == parallel, "both modes must export identical towns");
    }

    #[test]
    fn pier_village_fits_the_nearest_dry_ground_clear_of_the_landing() {
        let mut building = crate::BuildingRecipe::hut();
        building.atlas_size = 128;
        let fixture = |height| -> Vec<f32> {
            (0..101)
                .flat_map(|y| std::iter::repeat_n(if y < 12 { -2. } else { height }, 101))
                .collect()
        };
        let mut request = serde_json::json!({
            "recipe":{"schema_version":1,
                "settings":{"roads":crate::town::TownRoadSettings::default()},
                "catalogue":[{"id":"hut","building":building,"min_count":3,"max_count":3,"placement":"other"}]},
            "input":{"tile_seed":42,"sea_level":0,
                "terrain":{"origin":[-100,-20],"spacing":2,"width":101,"height":101,"heights":fixture(4.)},
                "rivers":[]},
            "landing":[0,10],
            "reservations":[{"centre":[0,24],"half_extents":[8,3],"yaw":0}],
            "pier_clearance":{"centre":[0,9],"half_extents":[10,12],"yaw":0}
        });
        let build = |request: &serde_json::Value| -> serde_json::Value {
            let request = CString::new(request.to_string()).unwrap();
            let town = unsafe { CreateMotuPierVillage(request.as_ptr(), ptr::null()) };
            assert!(
                !town.is_null(),
                "{}",
                unsafe { CStr::from_ptr(GetLastMotuTownError()) }.to_string_lossy()
            );
            let output = serde_json::from_slice(
                unsafe { CStr::from_ptr(ExportMotuTownJson(town)) }.to_bytes(),
            )
            .unwrap();
            unsafe { DestroyMotuTown(town) };
            output
        };
        let village = build(&request);
        assert_eq!(village["settlements"][0]["kind"], "village");
        assert_eq!(village["settlements"][0]["building_count"], 3);
        assert_eq!(village["road_count"], 0);
        let [x, y]: [f64; 2] =
            serde_json::from_value(village["settlements"][0]["centre"].clone()).unwrap();
        let distance = x.hypot(y - 10.);
        assert!(
            distance < 30.,
            "anchor should be beside the pier: {distance}m"
        );
        let clearance: Vec<ClearanceRect> =
            serde_json::from_str(village["clearance_json"].as_str().unwrap()).unwrap();
        for reservation in [&request["reservations"][0], &request["pier_clearance"]] {
            let reservation: ClearanceRect = serde_json::from_value(reservation.clone()).unwrap();
            assert!(
                clearance
                    .iter()
                    .all(|rect| !rect.contains(reservation.centre, 0.))
            );
        }

        request["reservations"] = serde_json::json!([]);
        request["roads_enabled"] = serde_json::json!(true);
        request["pier_clearance"] =
            serde_json::json!({"centre":[0,8],"half_extents":[4,3],"yaw":0});
        request["pier_road"] = serde_json::json!({
            "start": [0,10,4], "axis": [0,-1], "footprint": request["pier_clearance"]
        });
        let streets = build(&request);
        assert_eq!(
            streets["pier_access_connected"], true,
            "village roads: {}, sites: {}",
            streets["road_count"], streets["settlements"],
        );
        assert!(!streets["road_exits"].as_array().unwrap().is_empty());
        let network: motu::roads::RoadNetwork =
            serde_json::from_str(streets["roads_json"].as_str().unwrap()).unwrap();
        assert!(network.surface_height(motu::Vec2::new(0., 10.)).is_some());

        request["input"]["terrain"]["heights"] = serde_json::json!(fixture(-2.));
        let submerged = build(&request);
        assert_eq!(submerged["instances"], serde_json::json!([]));
        assert_eq!(submerged["settlements"], serde_json::json!([]));
    }

    #[test]
    fn native_town_exports_flat_meshes_shared_stone_and_grub_coordinates() {
        let mut building = crate::BuildingRecipe::hut();
        building.atlas_size = 128;
        building.decoration_anchors.push(crate::DecorationAnchor {
            id: "entrance-sign".into(),
            label: "Shop sign".into(),
            position: [2., -2.5, 2.],
            normal: [0., -3., 0.],
            twist_degrees: 0.,
        });
        let heights: Vec<f32> = (0_u16..101)
            .flat_map(|y| std::iter::repeat_n((f32::from(y) * 0.4).min(4.), 101))
            .collect();
        let request = serde_json::json!({
            "recipe": {"schema_version":1,"catalogue":[{"id":"hut","building_json":serde_json::to_string(&building).unwrap(),
                "min_count":1,"max_count":1,"placement":"centre"}]},
            "input":{"tile_seed":543,"sea_level":0,"terrain":{"origin":[0,0],"spacing":2,"width":101,"height":101,"heights":heights},
                "rivers":[{"points":[[100,150],[100,0]],"widths":[4,6]}]}
        });
        let request = CString::new(request.to_string()).unwrap();
        let town = unsafe { CreateMotuTown(request.as_ptr(), ptr::null()) };
        assert!(
            !town.is_null(),
            "{}",
            unsafe { CStr::from_ptr(GetLastMotuTownError()) }.to_string_lossy()
        );
        let text = unsafe { CStr::from_ptr(ExportMotuTownJson(town)) }
            .to_str()
            .unwrap();
        let exported: serde_json::Value = serde_json::from_str(text).unwrap();
        assert_eq!(exported["schema_version"], 2);
        assert_eq!(exported["roads_json"], "");
        assert_eq!(exported["road_count"], 0);
        assert_eq!(exported["road_exits"], serde_json::json!([]));
        assert_eq!(exported["wheat_fields"], serde_json::json!([]));
        assert_eq!(exported["instances"].as_array().unwrap().len(), 1);
        assert_eq!(exported["instances"][0]["entry_id"], "hut");
        assert_eq!(exported["instances"][0]["settlement_index"], 0);
        assert_eq!(exported["settlements"][0]["kind"], "capital");
        assert_eq!(exported["settlements"][0]["mouth"], exported["mouth"]);
        assert_eq!(
            exported["prototypes"][0]["decoration_anchors"],
            serde_json::json!([{
                "id": "entrance-sign", "label": "Shop sign", "position": [2., -2.5, 2.],
                "normal": [0., -1., 0.], "forward": [0., 0., 1.]
            }])
        );
        let supports = &exported["supports"];
        assert_eq!(
            supports["positions"].as_array().unwrap().len(),
            supports["grub_positions"].as_array().unwrap().len()
        );
        assert!(supports["positions"][0].is_number());
        assert_eq!(
            exported["support_material"]["grub_uniform"]
                .as_array()
                .unwrap()
                .len(),
            20
        );
        assert!(
            exported["support_material"]["albedo_png"]
                .as_str()
                .unwrap()
                .starts_with("iVBOR")
        );
        assert!(
            exported["prototypes"][0]["lods"][0]["parts"]
                .as_array()
                .unwrap()
                .iter()
                .all(|part| !["foundation", "stairs", "stair_treads"]
                    .contains(&part["material"].as_str().unwrap()))
        );
        let areas: Vec<crate::town::ClearanceRect> =
            serde_json::from_str(exported["clearance_json"].as_str().unwrap()).unwrap();
        assert!(!areas.is_empty());
        let blockers: Vec<crate::town::ClearanceRect> =
            serde::Deserialize::deserialize(&exported["routing_blockers"]).unwrap();
        assert_eq!(blockers, areas);
        unsafe {
            DestroyMotuTown(town);
        }
    }

    #[test]
    fn native_wheat_plots_are_oriented_xy_rectangles() {
        let field = crate::town::ClearanceRect {
            centre: [15., -9.],
            half_extents: [6.5, 3.],
            yaw: 0.75,
        };
        let output = crate::town::TownOutput {
            wheat_fields: vec![field],
            ..crate::town::TownOutput::default()
        };
        let exported: serde_json::Value =
            serde_json::from_str(&export::encode(&output).unwrap()).unwrap();
        assert_eq!(
            exported["wheat_fields"],
            serde_json::json!([{
                "centre": [15., -9.], "half_extents": [6.5, 3.], "yaw": 0.75
            }])
        );
        let mut old_output = serde_json::to_value(output).unwrap();
        old_output.as_object_mut().unwrap().remove("wheat_fields");
        let old_output: crate::town::TownOutput = serde_json::from_value(old_output).unwrap();
        assert!(old_output.wheat_fields.is_empty());
    }

    #[test]
    fn native_village_request_returns_all_sites_and_emits_empty_arrays() {
        let mut building = crate::BuildingRecipe::hut();
        building.atlas_size = 128;
        let mut request = serde_json::json!({
            "recipe": {"schema_version":1, "catalogue":[]},
            "village": {"schema_version":1, "catalogue":[{
                "id":"cottage", "building_json":serde_json::to_string(&building).unwrap(),
                "min_count":1, "max_count":1, "placement":"centre"
            }], "settings":{"min_dry_height": 5}},
            "input":{"tile_seed":33,"sea_level":0,"terrain":{
                "origin":[0,0],"spacing":10,"width":5,"height":3,
                "heights":[-2,-2,-2,-2,-2,4,4,4,4,4,4,4,4,4,4]
            }, "rivers":[{"points":[[30,20],[30,0]]},{"points":[[10,20],[10,0]]}]}
        });
        let package = |request: &serde_json::Value| -> serde_json::Value {
            let json = generate(&request.to_string(), Path::new("."), false).unwrap();
            serde_json::from_slice(json.as_bytes()).unwrap()
        };
        let output = package(&request);
        let sites = output["settlements"].as_array().unwrap();
        assert_eq!(sites.len(), 2);
        assert_eq!(sites[0]["kind"], "capital");
        assert_eq!(
            sites[0]["river_index"], 1,
            "a midpoint tie uses the lower X outlet"
        );
        assert_eq!(sites[0]["mouth"], output["mouth"]);
        assert_eq!(sites[0]["centre"], serde_json::json!([]));
        assert_eq!(sites[1]["kind"], "village");
        assert_eq!(sites[1]["building_count"], 0);
        assert_eq!(sites[1]["skipped_count"], 1);
        assert_eq!(sites[1]["centre"], serde_json::json!([]));
        request["input"]["rivers"] = serde_json::json!([]);
        let dry = package(&request);
        assert_eq!(dry["settlements"], serde_json::json!([]));
        assert_eq!(dry["mouth"], serde_json::json!([]));
    }
}
