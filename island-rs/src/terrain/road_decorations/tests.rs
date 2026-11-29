use super::*;
use crate::{
    ForestOptions,
    forest::ForestMeshes,
    roads::{RoadNetwork, RoadStation, RoadStrip},
    terrain::cart_tracks::CartTrackRun,
};

const PROP: Prefab = Prefab {
    index: 4,
    kind: 1,
    half_length: 0.9,
    half_width: 0.45,
    random_yaw: false,
    align_to_normal: false,
};

fn island() -> Island {
    let mut island = Island::shared_forest_fixture(ForestOptions::default());
    island.forest = ForestMeshes::default();
    island
}

fn run(points: &[[f32; 2]]) -> CartTrackRun {
    CartTrackRun {
        link_index: 0,
        points: points.iter().map(|p| [p[0], p[1], 40.]).collect(),
        joins_track: false,
    }
}

fn planner<'a>(
    island: &'a Island,
    tracks: &'a Tracks,
    blockers: &[DecorationClearance],
    seed: u64,
) -> Planner<'a> {
    Planner {
        island,
        tracks,
        seed,
        surface: Surface::new(island, blockers),
        obstacles: Obstacles::new(&[], None, &[]),
        plan: Plan::default(),
    }
}

#[test]
fn cart_spacing_uses_unique_dry_arclength_and_tries_the_other_verge() {
    let island = island();
    let runs = [
        run(&[[605., 680.], [705., 680.], [780., 680.]]),
        run(&[[780., 680.], [705., 680.], [605., 680.]]),
        run(&[[605., 720.], [780., 720.]]),
    ];
    let tracks = Tracks::new(&runs);
    assert!((tracks.length - 350.).abs() < 0.001);
    assert!(
        tracks
            .station(176.)
            .unwrap()
            .0
            .distance(Vec2::new(606., 720.))
            < 0.001
    );
    // Keep both entire northern verges occupied.
    let blockers = [680., 720.].map(|y| DecorationClearance {
        centre: [700., y + 3.5],
        half_extents: [100., 2.],
        yaw: 0.,
    });
    let mut spacing = Vec::new();
    for seed in 0..64 {
        let mut p = planner(&island, &tracks, &blockers, seed);
        p.cart_verges(&[PROP]);
        let mut previous = 0.;
        for marker in &p.plan.markers {
            let [x, y, h] = marker.position;
            let first = y < 700.;
            let gap = (if first { 680. } else { 720. }) - y - TRACK_HALF_WIDTH_METRES;
            assert!((PROP.half_length..=3.001).contains(&gap));
            assert_eq!(Vec3::from_array(marker.forward), Vec3::Y);
            assert!((h - 40.).abs() < 0.001);
            let distance = x - 605. + if first { 0. } else { 175. };
            assert!((24.999..75.001).contains(&(distance - previous)));
            spacing.push(distance - previous);
            previous = distance;
        }
        assert!(350. - previous <= 75.);
        if seed == 2 {
            let mut repeated = planner(&island, &tracks, &blockers, seed);
            repeated.cart_verges(&[PROP]);
            assert_eq!(p.plan, repeated.plan);
        }
    }
    let average = spacing.iter().sum::<f32>() / spacing.len() as f32;
    assert!((47. ..53.).contains(&average), "measured spacing {average}");
}

fn strip(start: usize, end: usize, a: Vec2, b: Vec2) -> RoadStrip {
    RoadStrip {
        source: start,
        start,
        end,
        half_width: 2.,
        stations: [a, b]
            .map(|point| RoadStation { point, height: 40. })
            .to_vec(),
    }
}

#[test]
fn only_unconnected_terminal_caps_receive_paved_markers() {
    let mut island = island();
    let a = Vec2::new(645., 650.);
    let b = Vec2::new(675., 650.);
    let c = Vec2::new(705., 650.);
    island
        .apply_town_roads(&RoadNetwork {
            strips: vec![strip(0, 1, a, b), strip(1, 2, b, c)],
            junctions: Vec::new(),
            shoulder: 1.,
        })
        .unwrap();
    for departure in [
        vec![[705., 650.], [720., 650.]], // Straight to another settlement or portal.
        vec![[704., 652.], [704., 675.]], // Side curb just inside the cap.
        vec![[704., 625.], [704., 675.]], // A section that passes through the terminal.
    ] {
        let tracks = Tracks::new(&[run(&departure)]);
        let mut p = planner(&island, &tracks, &[], 19);
        let mut rng = Rng::new(19);
        for (i, (ends, width, joined)) in island.terrain.paved_streets().enumerate() {
            p.street(ends, width, joined, i, &[PROP], &mut rng);
        }
        let caps: Vec<_> = p
            .plan
            .markers
            .iter()
            .filter(|m| m.id.contains("town-cap"))
            .collect();
        assert_eq!(
            caps.len(),
            1,
            "shared internal node and connected cap must remain clear: {caps:?}"
        );
        assert!(caps[0].id.ends_with("town-cap-0-0"));
        assert_eq!(Vec3::from_array(caps[0].forward), Vec3::X);
        assert!(
            island
                .terrain
                .road_coverage_at(xy(caps[0].position) / crate::ISLAND_WORLD_METRES)
                >= 0.5
        );
        assert!(p.plan.markers.iter().any(|m| m.id.contains("town-verge")));
    }
}

#[test]
fn facing_yaw_and_support_normal_form_an_independent_mount_frame() {
    use crate::{ISLAND_WORLD_METRES, Terrain};
    let mut island = island();
    let mut mesh = island.terrain.mesh().clone();
    for vertex in &mut mesh.vertices {
        vertex.z += (vertex.x - 0.35) * 0.12 + (vertex.y - 0.35) * 0.08;
    }
    island.terrain = Terrain::new(mesh);
    let tracks = Tracks::new(&[]);
    let point = Vec2::new(710., 705.);
    let normal = island
        .terrain
        .sample_accurate_surface(point / ISLAND_WORLD_METRES)
        .unwrap()
        .normal;
    assert!(normal.distance(Vec3::Z) > 0.1);
    for align_to_normal in [false, true] {
        for random_yaw in [false, true] {
            let mut planner = planner(&island, &tracks, &[], 7);
            let prefab = Prefab {
                align_to_normal,
                random_yaw,
                ..PROP
            };
            assert!(
                planner.place(prefab, point, Vec2::Y, prefab.spin(Vec2::Y), None, || {
                    "test".into()
                })
            );
            let marker = &planner.plan.markers[0];
            let up = Vec3::from_array(marker.up);
            let forward = Vec3::from_array(marker.forward);
            let expected_up = if align_to_normal { normal } else { Vec3::Z };
            let facing_road = Vec3::new(0., 1., -expected_up.y / expected_up.z).normalize();
            let expected_forward = if random_yaw {
                expected_up.cross(facing_road)
            } else {
                facing_road
            };
            assert!(up.distance(expected_up) < 1e-5);
            assert!(forward.distance(expected_forward) < 1e-5);
            assert!(up.dot(forward).abs() < 1e-5);
        }
    }
}

#[test]
fn signs_parcel_interiors_gates_and_bridge_sections_block_a_whole_footprint() {
    let fields: FieldPlan = serde_json::from_str(
        r#"{
        "fields":[{"outline":[610,610,40,630,610,40,630,625,40,610,625,40]}],
        "walls":[{"points":[650,620,40,680,620,40]}],
        "gates":[{"left":[671,650,40],"right":[673,650,40]}],
        "bushes":[{"position":[680,700,40],"clearance_radius":1.3}]}"#,
    )
    .unwrap();
    let signs = [Sign {
        position: [700., 700., 40.],
        direction: [1., 0.],
    }];
    let bridges = [DecorationClearance {
        centre: [730., 710.],
        half_extents: [13., 2.],
        yaw: 0.,
    }];
    let obstacles = Obstacles::new(&bridges, Some(&fields), &signs);
    for [x, y] in [
        [620., 620.],
        [660., 620.8],
        [672., 654.],
        [681.5, 700.],
        [701.6, 700.],
        [742.5, 710.],
    ] {
        assert!(obstacles.blocks(&footprint(Vec2::new(x, y), Vec2::X, 0.6, 0.6)));
    }
    assert!(!obstacles.blocks(&footprint(Vec2::new(670., 670.), Vec2::X, 1., 1.)));
}

#[test]
fn strict_ground_support_rejects_missing_wet_and_steep_terrain() {
    use crate::{ISLAND_WORLD_METRES, Mesh, Terrain, Vec3};
    let mut island = island();
    let point = Vec2::new(710., 705.);
    let open = Surface::new(&island, &[]);
    let support = |surface: &Surface<'_>, centre| {
        let (ground, _) = surface.prop_ground(centre)?;
        surface.check_prop_support(&footprint(centre, Vec2::X, 2., 1.), ground, Vec3::Z)
    };
    assert!(support(&open, point).is_some());
    assert!(support(&open, Vec2::new(601., 650.)).is_none());
    island.river_mesh = Mesh {
        vertices: [[708., 704.], [710., 704.], [710., 706.]]
            .map(|p| Vec3::new(p[0], p[1], 41.) / ISLAND_WORLD_METRES)
            .to_vec(),
        triangles: vec![0, 1, 2],
        ..Mesh::default()
    };
    assert!(support(&Surface::new(&island, &[]), point).is_none());
    island.river_mesh = Mesh::default();
    let mut mesh = island.terrain.mesh().clone();
    for vertex in &mut mesh.vertices {
        vertex.z += (vertex.x - 0.35) * 0.6;
    }
    island.terrain = Terrain::new(mesh);
    assert!(support(&Surface::new(&island, &[]), point).is_none());
}
