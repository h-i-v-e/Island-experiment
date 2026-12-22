use super::*;
use crate::caves::{CaveNetworkOptions, CaveWalkOptions};

fn hillside(rise: f32) -> Terrain {
    // No surface approaches the natural 60 degree cliff threshold.
    let mut mesh = Mesh::default();
    for row in 0..=100 {
        for col in 0..=100 {
            let xy = Vec2::new(col as f32, row as f32) * 2.0 + Vec2::splat(900.0);
            let z = 12.0 + rise * (90.0 - xy.distance(Vec2::splat(1000.0))).max(0.0);
            mesh.vertices.push(xy.extend(z) / WORLD);
            mesh.uv.push(xy / WORLD);
            if row > 0 && col > 0 {
                let i = row * 101 + col;
                mesh.triangles
                    .extend([i - 102, i - 101, i - 1, i - 101, i, i - 1]);
            }
        }
    }
    mesh.calculate_normals();
    Terrain::new(mesh)
}

fn placement(terrain: &Terrain) -> CaveSet {
    let set = CaveSet::generate_wandering(
        42,
        terrain,
        CaveOptions {
            enabled: 1,
            maximum_caves: 2,
            approach_slope: 25.0,
            approach_length: 4.0,
            side_margin: 0.5,
            minimum_face_height: 4.0,
            ..CaveOptions::default()
        },
        CaveNetworkOptions::default(),
        CaveWalkOptions {
            enabled: 1,
            ..CaveWalkOptions::default()
        },
        |_| false,
    )
    .unwrap();
    assert!(set.caves.is_empty());
    set
}

#[test]
fn hillside_cut_is_local_consistent_and_repeatable() {
    let mut terrain = hillside(0.31);
    let mut caves = placement(&terrain);
    let mut lod1 = terrain.mesh.clone();
    let mut lod2 = terrain.mesh.clone();
    let original = terrain.mesh.vertices.clone();
    try_carve(
        42,
        &mut terrain,
        [&mut lod1, &mut lod2],
        &mut caves,
        &|_| false,
    );
    assert_eq!(caves.caves.len(), 1, "{:?}", caves.stats);
    let cave = &caves.caves[0];
    assert!(!cave.entrance_collider.triangles.is_empty());
    assert!(cave.nodes.len() >= 3);
    caves.validate().unwrap();
    assert_eq!(terrain.mesh.vertices, lod1.vertices);
    assert_eq!(lod1.vertices, lod2.vertices);
    assert_ne!(terrain.mesh.vertices, original);
    for (p, before) in terrain.mesh.vertices.iter().zip(original) {
        assert_eq!(p.truncate(), before.truncate());
        assert!(p.z <= before.z);
        if p.z < before.z {
            assert!((before.z - p.z) * WORLD <= MAX_CUT);
            assert!((p.truncate() * WORLD).distance(cave.entrance.truncate()) < 40.0);
        }
    }
    let mut repeat = hillside(0.31);
    let mut repeat_set = placement(&repeat);
    try_carve(
        42,
        &mut repeat,
        [&mut Mesh::default(), &mut Mesh::default()],
        &mut repeat_set,
        &|_| false,
    );
    assert_eq!(caves, repeat_set);
    assert_eq!(terrain, repeat);
    // Do not try to fill a vacant second slot by carving another entrance.
    try_carve(
        31,
        &mut repeat,
        [&mut Mesh::default(), &mut Mesh::default()],
        &mut repeat_set,
        &|_| false,
    );
    assert_eq!(caves, repeat_set);
    assert_eq!(terrain, repeat);
}

#[test]
fn flat_disabled_and_protected_land_is_unchanged() {
    for (rise, enabled, protected) in [(0.0, 1, false), (0.31, 0, false), (0.31, 1, true)] {
        let mut terrain = hillside(rise);
        let mut caves = placement(&terrain);
        caves.options.enabled = enabled;
        let before = terrain.mesh.clone();
        try_carve(
            42,
            &mut terrain,
            [&mut Mesh::default(), &mut Mesh::default()],
            &mut caves,
            &|_| protected,
        );
        assert_eq!(terrain.mesh, before);
        assert!(caves.caves.is_empty());
    }
}

#[test]
fn rejected_trial_restores_every_vertex() {
    let mut terrain = hillside(0.31);
    let mut caves = placement(&terrain);
    caves.options.approach_slope = 1.0;
    caves.options.approach_step = 0.08;
    let before = terrain.mesh.clone();
    let site = Cut::plan(&terrain, Vec2::new(976.0, 1000.0), Vec2::X, &caves.options).unwrap();
    assert!(site.patch(&terrain, &|_| false).is_some());
    try_carve(
        42,
        &mut terrain,
        [&mut Mesh::default(), &mut Mesh::default()],
        &mut caves,
        &|_| false,
    );
    assert!(caves.caves.is_empty());
    assert_eq!(terrain.mesh, before);
}

#[test]
fn straight_passages_also_use_the_hillside_fallback() {
    let mut terrain = hillside(0.31);
    let mut caves = placement(&terrain);
    caves.walk_options.enabled = 0;
    caves.options.length_min = 20.0;
    caves.options.length_max = 20.0;
    caves.options.chamber_width = 5.0;
    caves.options.chamber_height = 4.0;
    try_carve(
        42,
        &mut terrain,
        [&mut Mesh::default(), &mut Mesh::default()],
        &mut caves,
        &|_| false,
    );
    assert_eq!(caves.caves.len(), 1, "{:?}", caves.stats);
    caves.validate().unwrap();
}
