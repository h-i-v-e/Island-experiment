use super::*;
use crate::{
    ForestOptions,
    roads::{RoadStation, RoadStrip},
};
use serde_json::{Value, json};

fn fixture() -> Island {
    Island::shared_forest_fixture(ForestOptions {
        noise_threshold: 0.,
        ..Default::default()
    })
}

fn request() -> Value {
    let roads = RoadNetwork {
        strips: vec![RoadStrip {
            source: 0,
            start: 0,
            end: 1,
            half_width: 2.,
            stations: [645., 675.]
                .map(|x| RoadStation {
                    point: Vec2::new(x, 650.),
                    height: 39.,
                })
                .to_vec(),
        }],
        junctions: Vec::new(),
        shoulder: 2.,
    };
    json!({
        "flag": [660, 650], "landing": [680, 720], "water": [700, 660],
        "roads": roads, "foundations": [],
        "clearance": [{"centre":[660,650],"half_extents":[20,5],"yaw":0}]
    })
}

fn apply(island: &mut Island, request: &Value) -> Result<(), String> {
    let json = CString::new(request.to_string()).unwrap();
    let status = unsafe { ApplyColonyVillageJson(ptr::from_mut(island).cast(), json.as_ptr()) };
    let message = unsafe { CStr::from_ptr(GetLastCoastalTownError()) }
        .to_str()
        .unwrap();
    if status == 1 {
        assert!(message.is_empty());
        Ok(())
    } else {
        assert_eq!(status, 0);
        Err(message.to_owned())
    }
}

#[test]
fn ordinary_island_grades_once_clears_owners_and_restores_the_same_prepared_village() {
    let mut island = fixture();
    let mut request = request();
    let tree = island.forest_meshes().placements()[0].anchor.truncate() * ISLAND_WORLD_METRES;
    request["clearance"].as_array_mut().unwrap().push(json!({
        "centre": tree, "half_extents":[2,2], "yaw":0
    }));
    let count = island.forest_meshes().placements().len();
    let landing = Vec2::new(680., 720.) / ISLAND_WORLD_METRES;
    let original = island.terrain().sample_accurate_surface(landing).unwrap();
    apply(&mut island, &request).unwrap();
    let terrain = island.terrain();
    assert!(island.forest_meshes().placements().len() < count);
    assert_eq!(terrain.sample_accurate_surface(landing), Some(original));
    let centre = Vec2::new(660., 650.) / ISLAND_WORLD_METRES;
    assert!(terrain.road_coverage_at(centre) > 0.99);
    assert!((terrain.sample(centre.x, centre.y) * ISLAND_WORLD_METRES - 39.).abs() < 0.01);
    assert!(
        terrain
            .vertices()
            .iter()
            .any(|v| terrain.footpath_coverage_at(v.truncate()) > 0.98)
    );
    assert!(apply(&mut island, &request).is_err());
    let path =
        std::env::temp_dir().join(format!("motu-colony-{}.motuprepared", std::process::id()));
    island
        .save_prepared_snapshot(&path, &[23; 32], b"approved layout")
        .unwrap();
    assert!(Island::load_prepared_snapshot(&path, &[22; 32]).is_err());
    let (restored, town) = Island::load_prepared_snapshot(&path, &[23; 32]).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(&town, b"approved layout");
    assert_eq!(island, restored);
}

#[test]
fn water_or_landing_on_a_street_rejects_the_candidate_before_clearing() {
    let original = fixture();
    let mut island = original.clone();
    for reserved in ["water", "landing"] {
        let mut site = request();
        site[reserved] = json!([660, 650]);
        assert!(
            apply(&mut island, &site)
                .unwrap_err()
                .contains("encroaches")
        );
        assert_eq!(island, original);
    }
}

#[test]
fn a_blocked_route_restores_original_terrain_and_vegetation() {
    let mut island = fixture();
    let mut site = request();
    site["foundations"] = json!([{"centre":[700,680],"half_extents":[110,1],"yaw":0}]);
    let original = island.clone();
    assert!(apply(&mut island, &site).unwrap_err().contains("route"));
    assert_eq!(island, original);
}

#[test]
fn optional_survey_points_allow_the_editor_to_prepare_a_village() {
    let mut site = request();
    site["water"] = json!([]);
    site.as_object_mut().unwrap().remove("landing");
    site["roads"] = Value::Null;
    let mut island = fixture();
    apply(&mut island, &site).unwrap();
    assert!(!island.terrain().has_road_coverage());
    site["water"] = json!([100]);
    assert!(apply(&mut island, &site).is_err());
}
