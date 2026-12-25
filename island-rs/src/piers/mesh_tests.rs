use super::*;

fn frame() -> Frame {
    Frame {
        shore: Vec2::new(412., -382.),
        axis: Vec2::new(0.6, 0.8),
        tip: 36.,
        deck: 1.28,
        sea: 0.,
        edge: 2.25,
        berth_side: -1.,
    }
}

fn seabed(frame: Frame, p: Vec2) -> f32 {
    let relative = p - frame.shore;
    let x = relative.dot(frame.axis);
    let y = relative.dot(frame.axis.perp());
    x.mul_add(-0.15, y * 0.08)
}

fn check_faces(mesh: &Mesh) {
    assert_eq!(mesh.vertices.len(), mesh.normals.len());
    assert_eq!(mesh.vertices.len(), mesh.uv.len());
    assert!(mesh.uv.iter().all(|uv| uv.is_finite()));
    assert!(mesh.vertices.iter().all(|p| p.is_finite()));
    assert!(!mesh.triangles.is_empty());
    for triangle in mesh.triangles.chunks_exact(3) {
        let [a, b, c] = [triangle[0], triangle[1], triangle[2]].map(|i| mesh.vertices[i as usize]);
        let cross = (b - a).cross(c - a);
        for &index in triangle {
            let normal = mesh.normals[index as usize];
            assert!(normal.is_normalized());
            assert!(
                cross.dot(normal) > 0.,
                "collapsed or inverted face {a}, {b}, {c}"
            );
        }
    }
}

#[test]
fn detail_batches_preserve_the_station_and_edge_of_the_deck_seam() {
    let frame = frame();
    let sample = |p| Some(seabed(frame, p));
    let mut meshes = PierMeshes::default();
    build_quay(&mut meshes, frame, &sample).unwrap();
    build_deck(&mut meshes, frame);
    build_bents(&mut meshes, frame, &sample).unwrap();
    build_moorings(&mut meshes, frame, 25., 18.);
    for mesh in [
        &meshes.timber,
        &meshes.stone,
        &meshes.metal,
        &meshes.coarse_timber,
        &meshes.coarse_stone,
    ] {
        check_faces(mesh);
    }
    for y in [-frame.edge, frame.edge] {
        let seam = Vec3::new(FRONT, y, frame.deck);
        for mesh in [
            &meshes.timber,
            &meshes.stone,
            &meshes.coarse_timber,
            &meshes.coarse_stone,
        ] {
            assert!(mesh.vertices.iter().any(|p| p.distance(seam) < 1e-5));
        }
    }
    assert!(meshes.timber.triangles.len() > 2 * meshes.coarse_timber.triangles.len());
    assert!(meshes.stone.triangles.len() > 2 * meshes.coarse_stone.triangles.len());
}

#[test]
fn each_pile_foot_follows_the_local_seabed_and_open_bays_keep_hull_room() {
    let frame = frame();
    let sample = |p| Some(seabed(frame, p));
    let bent = Bent::new(frame, &sample, 20.).unwrap();
    assert!(bent.bottom[1].z - bent.bottom[0].z > 0.25);
    for foot in bent.bottom {
        let bed = seabed(frame, frame.world(foot).truncate());
        assert!(bed - foot.z >= FOUNDATION_EMBED);
    }

    let mut meshes = PierMeshes::default();
    build_deck(&mut meshes, frame);
    build_bents(&mut meshes, frame, &sample).unwrap();
    let mut bents = stations(FRONT + 0.84, frame.tip - 0.43, PILE_BAY);
    let x = f32::midpoint(bents.next().unwrap(), bents.next().unwrap());
    assert!(
        meshes
            .coarse_timber
            .triangles
            .chunks_exact(3)
            .all(|triangle| {
                let p = [triangle[0], triangle[1], triangle[2]]
                    .map(|i| meshes.coarse_timber.vertices[i as usize]);
                p.iter().all(|v| v.z > frame.sea)
                    || p.iter().all(|v| v.x > x + 0.5)
                    || p.iter().all(|v| v.x < x - 0.5)
            })
    );
}

#[test]
fn navigation_connects_the_whole_flat_yard_to_the_clear_deck_lane() {
    for berth_side in [-1., 1.] {
        let frame = Frame {
            berth_side,
            ..frame()
        };
        let mut navigation = Mesh::default();
        build_walkway(&mut navigation, frame);
        check_faces(&navigation);
        assert!(navigation.normals.iter().all(|n| n.z > 0.999));
        for p in &navigation.vertices {
            assert!((p.z - frame.deck).abs() < 1e-6);
            assert!(p.x <= FRONT || p.y.abs() < frame.edge);
        }

        let bridge = BRIDGE_ACROSS.map(|y| Vec3::new(FRONT, -berth_side * y, frame.deck));
        assert!(navigation.triangles.chunks_exact(3).any(|triangle| {
            bridge.iter().all(|seam| {
                triangle
                    .iter()
                    .any(|i| navigation.vertices[*i as usize] == *seam)
            })
        }));

        let lane = frame.edge * 2. - BERTH_WALK_INSET - CARGO_WALK_INSET;
        let expected = (FRONT - BACK) * 2. * HALF_WIDTH + (frame.tip - FRONT) * lane;
        assert!((top_area(&navigation, frame.deck) - expected).abs() < 0.001);
        for y in [
            berth_side * (frame.edge - BERTH_WALK_INSET),
            -berth_side * (frame.edge - CARGO_WALK_INSET),
        ] {
            // Both adjacent yard strips and the clear timber lane meet here.
            assert!(
                navigation
                    .vertices
                    .iter()
                    .filter(|p| p.distance(Vec3::new(FRONT, y, frame.deck)) < 1e-6)
                    .count()
                    >= 3
            );
        }
    }
}

fn top_area(mesh: &Mesh, height: f32) -> f32 {
    mesh.triangles
        .chunks_exact(3)
        .filter_map(|indices| {
            let points = [indices[0], indices[1], indices[2]].map(|i| mesh.vertices[i as usize]);
            let [a, b, c] = points;
            points
                .iter()
                .all(|p| (p.z - height).abs() < 1e-5)
                .then(|| (b - a).cross(c - a).z * 0.5)
        })
        .sum()
}

#[test]
fn yard_is_level_with_a_vertical_embedded_face_at_both_detail_levels() {
    let frame = frame();
    let mut meshes = PierMeshes::default();
    let deep_corner = frame.world(Vec3::new(FRONT, HALF_WIDTH, 0.)).truncate();
    let sample = |p: Vec2| {
        Some(if p.distance(deep_corner) < 0.1 {
            -7.
        } else {
            -0.8
        })
    };
    build_quay(&mut meshes, frame, &sample).unwrap();
    for mesh in [&meshes.stone, &meshes.coarse_stone] {
        check_faces(mesh);
        assert!(mesh.vertices.iter().all(|p| p.z <= frame.deck + 1e-5));
        assert!((top_area(mesh, frame.deck) - 40. * 22.).abs() < 1e-3);
        for y in [-HALF_WIDTH, HALF_WIDTH] {
            for x in [BACK, FRONT] {
                let corner = Vec3::new(x, y, frame.deck);
                assert!(mesh.vertices.iter().any(|p| p.distance(corner) < 1e-5));
            }
        }
        assert!(mesh.vertices.iter().zip(&mesh.normals).any(|(p, n)| {
            p.z <= -7. - FOUNDATION_EMBED
                && n.dot(Vec3::X) > 0.999
                && (p.x - (FRONT - COPING_OVERHANG)).abs() < 1e-5
        }));
    }
    assert!(meshes.coarse_stone.triangles.len() / 3 < 200);
    assert!(meshes.stone.triangles.len() / 3 < 5000);
}

#[test]
fn footprint_and_warehouse_follow_the_rotated_yard_in_world_space() {
    let frame = Frame {
        shore: Vec2::new(1918., 1881.),
        ..frame()
    };
    let layout = PierLayout {
        shore: frame.shore,
        start: frame.world(Vec3::new(-11., 0., 4.2)),
        end: frame.shore + frame.axis * frame.tip,
        axis: frame.axis,
        deck_height: frame.deck,
        width: frame.edge * 2.,
        berth_side: frame.berth_side,
        berth: super::super::PierBerth {
            position: frame.world(Vec3::new(25., -11., 0.)),
            approach: frame.world(Vec3::new(80., -11., 0.)),
            heading: -frame.axis,
            min_depth: 5.,
            length: 42.,
            width: 16.,
        },
    };
    let meshes = build_pier_meshes(&layout, &|_| Some(-3.)).unwrap();
    for mesh in [
        &meshes.stone,
        &meshes.coarse_stone,
        &meshes.collision,
        &meshes.navigation,
    ] {
        check_faces(mesh);
        for y in [-HALF_WIDTH, HALF_WIDTH] {
            let point = frame.world(Vec3::new(FRONT, y, frame.deck));
            assert!(mesh.vertices.iter().any(|p| p.distance(point) < 0.001));
        }
    }
    let warehouse = layout.warehouse_position();
    let gate = warehouse + frame.axis.extend(0.) * 5.4;
    let landing = frame.world(Vec3::new(FRONT, 0., frame.deck));
    assert!((gate.distance(landing) - 5.).abs() < 0.001);
    assert!(
        layout
            .quay_road()
            .distance(frame.world(Vec3::new(BACK, 0., frame.deck)))
            < 0.001
    );
    let office = warehouse.truncate() - frame.axis.perp() * 17.25;
    assert!(layout.warehouse_clearance().intersects_circle(office, 0.));
    assert!(layout.quay_clearance().intersects_circle(office, 0.));
    assert!(
        !layout
            .warehouse_clearance()
            .intersects_circle(landing.truncate(), 1.)
    );
}

#[test]
fn cargo_points_stay_along_the_quayside_edge_clear_of_navigation_and_boarding() {
    let frame = frame();
    let berth_station = 25.;
    let points = prop_points(frame, berth_station);
    assert_eq!(points.len(), 3);
    for point in points {
        let local = point.position.truncate() - frame.shore;
        let station = local.dot(frame.axis);
        let lateral = local.dot(frame.axis.perp());
        assert!((FRONT..berth_station - 3.).contains(&station));
        assert!(lateral * frame.berth_side < 0.);
        assert!(lateral.abs() > frame.edge - CARGO_WALK_INSET + 0.45);
        assert!((point.position.z - frame.deck).abs() < 1e-6);
        assert!(point.heading.distance(frame.axis) < 1e-6);
        assert_eq!(point.kind, "cargo");
    }
}

#[test]
fn missing_or_invalid_terrain_rejects_the_fitted_structure() {
    let frame = frame();
    let mut meshes = PierMeshes::default();
    assert!(build_quay(&mut meshes, frame, &|_| None).is_none());
    assert!(build_bents(&mut meshes, frame, &|_| Some(f32::NAN)).is_none());
}
