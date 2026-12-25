//! Run with `cargo test --manifest-path island-rs/Cargo.toml --offline --release --lib real_starting_harbours -- --ignored --nocapture`.

use super::{CapitalPier, ISLAND_WORLD_METRES, Island, Vec2};
use crate::{CoastalStripOptions, IslandOptions};
use std::{env, path::PathBuf, time::Instant};

// OpenSeaWorld starts on southern section zero. Terrain and river options
// follow the scene. Vegetation uses the native defaults and caves are off.
fn southern_coast(world: u32) -> Island {
    let options = IslandOptions {
        water_ratio: 0.95,
        hydraulic_erosion_strength: 4.,
        river_source_catchment_hectares: 2.,
        river_source_elevation_boost: 0.,
        river_maximum_width_metres: 5.,
        river_source_depth_metres: 0.5,
        river_maximum_depth_metres: 1.5,
        ..IslandOptions::default()
    };
    let strip = CoastalStripOptions {
        section_count: 9,
        ..CoastalStripOptions::default()
    };
    let seed = u64::from(world ^ 0x6D2B_79F5);
    // Optional scratch cache for repeated planner comparisons. The snapshot
    // must precede any excavation, grading or decoration clearance.
    let snapshot = env::var_os("MOTU_HARBOUR_SURVEY_DIR")
        .map(|dir| PathBuf::from(dir).join(format!("world-{world}.snapshot")));
    if let Some(path) = snapshot.as_ref().filter(|path| path.exists()) {
        let island = Island::load(path).unwrap();
        assert_eq!(island.seed, seed);
        assert_eq!(island.options, options);
        assert_eq!(island.coastal_strip, Some(strip));
        return island;
    }
    let island = Island::generate_coastal_strip(seed, options, strip)
        .unwrap_or_else(|error| panic!("world {world}: {error}"));
    if let Some(path) = snapshot {
        island.save(path).unwrap();
    }
    island
}

#[test]
#[ignore = "Generates five full-size coasts and excavates real Explorer harbours"]
fn real_starting_harbours() {
    let centre = Vec2::splat(ISLAND_WORLD_METRES * 0.5);
    let mut missing = 0;
    let mut sheltered_count = 0;
    for world in [1840, 42, 666, 2026, 0] {
        let start = Instant::now();
        let mut island = southern_coast(world);
        let terrain = start.elapsed();
        // As in TownNative, reserve the basin before surveying any roads.
        // Time the optional search separately. The mandatory search repeats
        // it when falling back, so do not add the two as a runtime estimate.
        let search = Instant::now();
        let sheltered = island.prepare_sheltered_harbour(centre, &[]).unwrap();
        let inlet = search.elapsed();
        eprint!("world={world} terrain={terrain:.2?} inlet={inlet:.2?} ");
        let (site, result) = if let Some(pier) = sheltered {
            sheltered_count += 1;
            ("sheltered", Some(pier))
        } else {
            let fallback = Instant::now();
            let result = island.prepare_coastal_harbour(centre, &[]).unwrap();
            eprint!("fallback={:.2?} ", fallback.elapsed());
            ("fallback", result)
        };
        let Some(pier) = result else {
            eprintln!("no harbour");
            missing += 1;
            continue;
        };
        let layout = &pier.layout;
        let route = if pier.channel_waypoints.is_empty() {
            "straight"
        } else {
            "channel"
        };
        eprintln!(
            "{site} landing={:.1?} berth={:.1?} basin={:.1?} route={route} waypoints={}",
            layout.quay_road().to_array(),
            layout.berth.position.to_array(),
            layout.berth.approach.to_array(),
            pier.channel_waypoints.len() / 3
        );
        check_route(&island, &pier);
    }
    assert_eq!(missing, 0, "a starting section lost its Explorer harbour");
    assert!(sheltered_count > 0, "every real coast used the fallback");
}

fn check_route(island: &Island, pier: &CapitalPier) {
    let plan = island.harbour.as_ref().expect("harbour installed");
    assert_eq!(plan.layout, pier.layout);
    assert!(!pier.wall.triangles.is_empty());
    assert!(pier.lighthouse.position.is_finite());
    assert!(pier.lighthouse.facing.is_normalized());
    let deck = pier.layout.deck_height;
    let axis = pier.layout.axis;
    let gate = pier.layout.quay_road().truncate();
    for across in [-19., -9., 0., 9., 19.] {
        for along in [0., 5., 12., 17., 22.] {
            let point = gate + axis * along + axis.perp() * across;
            let bed = island.pier_height(point).expect("quay on coast");
            assert!(bed < deck, "terrain protrudes through paving at {point}");
        }
    }
    let landing = island.pier_height(gate).unwrap();
    assert!(
        deck - landing < 0.22,
        "step at quay entrance: {}",
        deck - landing
    );
    assert!(plan.certify(&|point| island.pier_height(point)));
    let route = &pier.channel_waypoints;
    if route.is_empty() {
        return;
    }
    let berth = &pier.layout.berth;
    assert!(route.len() >= 6 && route.len().is_multiple_of(3));
    assert_eq!(&route[..3], &berth.approach.to_array());
    for waypoint in route.chunks_exact(3) {
        let point = Vec2::new(waypoint[0], waypoint[1]);
        let bed = island.pier_height(point).expect("waypoint on coast");
        assert!(waypoint[2] - bed >= berth.min_depth, "shoal at {point}");
    }
}
