use super::*;
use serde_json::{Value, json};

fn request() -> Value {
    let mut hut = crate::BuildingRecipe::hut();
    hut.atlas_size = 128;
    json!({
        "recipe": {
            "schema_version": 1,
            "catalogue": [{
                "id": "hut", "building_json": serde_json::to_string(&hut).unwrap(),
                "min_count": 3, "max_count": 3, "placement": "centre"
            }]
        },
        "input": {
            "tile_seed": 42, "sea_level": 0, "rivers": [],
            "terrain": {
                "origin": [0, 0], "spacing": 2, "width": 101, "height": 101,
                "heights": vec![4.; 101 * 101]
            }
        },
        "flag": [107.25, 99.5],
        "reservations": [{"centre": [120,100], "half_extents": [3,3], "yaw": 0}]
    })
}

fn build(request: &Value) -> Result<CString, String> {
    let request = CString::new(request.to_string()).unwrap();
    // Exercise the exact managed interface, including null and ownership semantics.
    unsafe {
        let handle = CreateMotuColonyVillage(request.as_ptr(), ptr::null());
        if handle.is_null() {
            return Err(CStr::from_ptr(GetLastMotuTownError())
                .to_str()
                .unwrap()
                .into());
        }
        let result = CStr::from_ptr(ExportMotuTownJson(handle)).to_owned();
        DestroyMotuTown(handle);
        Ok(result)
    }
}

#[test]
fn colony_is_deterministic_with_connected_frontages_and_an_open_common() {
    let request = request();
    let bytes = build(&request).unwrap();
    assert!(
        bytes == build(&request).unwrap(),
        "the same claim must reproduce the same building meshes and street layout"
    );
    let output: Value = serde_json::from_slice(bytes.to_bytes()).unwrap();
    assert_eq!(output["settlements"].as_array().unwrap().len(), 1);
    let village = &output["settlements"][0];
    assert_eq!(village["kind"], "village");
    assert_eq!(village["centre"], request["flag"]);
    assert_eq!(village["building_count"], 3);
    assert_eq!(output["mouth"], json!([]));
    assert_eq!(output["pier_layout_json"], "");
    assert_eq!(output["bridge_candidates"], json!([]));
    assert_eq!(output["prototypes"].as_array().unwrap().len(), 1);
    assert!(output["road_count"].as_u64().unwrap() > 0);
    assert!(!output["road_exits"].as_array().unwrap().is_empty());
    for instance in output["instances"].as_array().unwrap() {
        assert!(!instance["frontage"].is_null());
        assert_eq!(instance["settlement_index"], 0);
    }
    let roads: motu::roads::RoadNetwork =
        serde_json::from_str(output["roads_json"].as_str().unwrap()).unwrap();
    let clearance: Vec<ClearanceRect> =
        serde_json::from_str(output["clearance_json"].as_str().unwrap()).unwrap();
    let flag = [107.25, 99.5];
    assert!(clearance.iter().any(|rect| rect.contains(flag, -4.99)));
    let blockers = Vec::<ClearanceRect>::deserialize(&output["routing_blockers"]).unwrap();
    assert!(blockers.iter().any(|rect| rect.contains(flag, -4.99)));
    assert!(
        blockers
            .iter()
            .any(|rect| rect.contains([120., 100.], -2.99))
    );
    assert!(
        clearance
            .iter()
            .all(|rect| !rect.contains([120., 100.], 0.))
    );
    for corner in [[0., 0.], [-5., -5.], [5., -5.], [-5., 5.], [5., 5.]] {
        let point = motu::Vec2::from_array(flag) + motu::Vec2::from_array(corner);
        assert!(roads.surface_height(point).is_none());
        for footprint in output["footpath_blockers"].as_array().unwrap() {
            let rect = ClearanceRect::deserialize(footprint).unwrap();
            assert!(!rect.contains(point.to_array(), 0.));
        }
    }
}

#[test]
fn colony_does_not_move_an_unsafe_flag_or_accept_a_single_house() {
    let mut sample = request();
    sample["flag"] = json!([120., 100.]);
    assert!(build(&sample).unwrap_err().contains("common"));
    sample["flag"] = json!([0., 0.]);
    assert!(build(&sample).unwrap_err().contains("common"));
    sample["flag"] = json!([100., 100.]);
    sample["input"]["protected_terrain"] = json!([{"min":[98,98],"max":[102,102]}]);
    assert!(build(&sample).unwrap_err().contains("common"));
    sample["input"]["protected_terrain"] = json!([]);
    sample["input"]["terrain"]["heights"][50 * 101 + 50] = json!(-1.);
    assert!(build(&sample).unwrap_err().contains("common"));
    sample["input"]["terrain"]["heights"][50 * 101 + 50] = json!(4.);
    sample["input"]["rivers"] = json!([{"points":[[100,70],[100,120]]}]);
    assert!(build(&sample).unwrap_err().contains("common"));
    sample["input"]["rivers"] = json!([]);
    sample["recipe"]["catalogue"][0]["min_count"] = json!(1);
    sample["recipe"]["catalogue"][0]["max_count"] = json!(1);
    assert!(build(&sample).unwrap_err().contains("two buildings"));
}
