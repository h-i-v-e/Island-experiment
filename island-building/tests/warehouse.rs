use island_building::{
    BuildingPrototype, BuildingRecipe, MaterialSlot, OpeningKind, collision::BoxCollider,
    generate_with_base, stairs,
};
use std::path::Path;

fn recipe() -> BuildingRecipe {
    let mut r: BuildingRecipe =
        serde_json::from_str(include_str!("../recipes/dockyard-warehouse.json")).unwrap();
    r.atlas_size = 128;
    r
}

fn warehouse() -> BuildingPrototype {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("recipes");
    generate_with_base(&recipe(), &base).unwrap()
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.001
}

#[test]
fn preview_keeps_lime_mortar_across_every_course_and_both_tile_edges() {
    let p = warehouse();
    let wall = p
        .materials
        .iter()
        .find(|m| m.slot == MaterialSlot::Wall)
        .unwrap();
    let size = wall.size as usize;
    let mortar = |pixel: &[u8]| u16::from(pixel[1]) * 4 > u16::from(pixel[0]) * 3;
    let row = |y: usize| wall.albedo[y * size * 4..(y + 1) * size * 4].chunks_exact(4);
    for y in (0..24).map(|i| i * size / 24).chain([size - 1]) {
        assert!(row(y).all(mortar), "interrupted mortar at row {y}");
    }
    assert!(row(size / 48).filter(|p| !mortar(p)).count() > size * 3 / 4);
}

#[test]
fn stone_returns_wrap_the_store_and_the_two_free_office_corners() {
    let p = warehouse();
    for lod in &p.lods[..2] {
        let stone = &lod
            .parts
            .iter()
            .find(|part| part.material == MaterialSlot::StoneSlab)
            .unwrap()
            .mesh;
        for (x, y) in [(5.4, -13.5), (5.4, 13.5), (4.2, -17.25)] {
            for sign in [-1., 1.] {
                let corner = [sign * (x + 0.03), y + 0.03 * f32::signum(y)];
                for axis in 0..2 {
                    assert!(
                        stone.positions.iter().zip(&stone.normals).any(|(v, n)| {
                            close(v[0], corner[0])
                                && close(v[1], corner[1])
                                && v[2] < 0.1
                                && n[axis] * corner[axis].signum() > 0.99
                        }),
                        "missing return {axis} at {corner:?}"
                    );
                }
            }
        }
        assert!(stone.positions.iter().all(|p| p[0].abs() > 3.4));
    }
}

#[test]
fn projecting_slate_sits_on_white_boards_at_the_store_and_office_eaves() {
    let p = warehouse();
    let paint = island_building::materials::colour(&p.recipe, MaterialSlot::Fascia);
    assert!(paint[..3].iter().all(|v| (*v - 0.90).abs() < 0.001));
    assert!(!p.materials.iter().any(|m| m.slot == MaterialSlot::Fascia));
    assert!(p.materials.iter().any(|m| m.slot == MaterialSlot::Timber));
    for (level, lod) in p.lods[..2].iter().enumerate() {
        let mesh = |slot| {
            &lod.parts
                .iter()
                .find(|part| part.material == slot)
                .unwrap()
                .mesh
        };
        let slate = mesh(MaterialSlot::Roof);
        let fascia = mesh(MaterialSlot::Fascia);
        for (x, y) in [(5.72, -13.82), (4.52, -17.57)] {
            let (low, high) = slate
                .positions
                .iter()
                .filter(|v| close(v[0], x) && close(v[1], y))
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), v| {
                    (a.min(v[2]), b.max(v[2]))
                });
            assert!(close(high - low, if level == 0 { 0.018 } else { 0.008 }));

            // Fascia, sloping verge and underside meet at one inset corner.
            for axis in 0..3 {
                assert!(
                    fascia.positions.iter().zip(&fascia.normals).any(|(v, n)| {
                        close(v[0], x - 0.025)
                            && close(v[1], y + 0.025)
                            && n[axis] * if axis == 0 { 1. } else { -1. } > 0.8
                    }),
                    "missing roof board on axis {axis} at ({x}, {y})"
                );
            }
        }
    }
}

#[test]
fn four_goods_gates_have_paired_leaves_and_a_single_threshold_each() {
    let p = warehouse();
    let gates = &p.recipe.warehouse.as_ref().unwrap().goods_doors;
    assert_eq!(gates.len(), 4);
    assert_eq!(p.doors.len(), 10);
    assert_eq!(
        island_building::geometry::foundation::stairs(&p.recipe).count(),
        5
    );
    for gate in gates {
        let opening = p.recipe.openings.iter().find(|o| &o.id == gate).unwrap();
        assert_eq!(opening.kind, OpeningKind::Door);
        let mut leaves = p.doors.iter().filter(|d| d.id.starts_with(gate));
        let (left, right) = (leaves.next().unwrap(), leaves.next().unwrap());
        assert!(leaves.next().is_none());
        assert!(close(left.width, right.width));
        assert!(close(left.width + right.width + 0.012, opening.width));
        assert!(close(left.swing_angle, -right.swing_angle));
        assert!(close(
            (left.hinge[1] - right.hinge[1]).abs(),
            opening.width - 0.006
        ));
    }
    for id in ["staff-door", "extension-door-tally-office"] {
        assert_eq!(p.doors.iter().filter(|d| d.id.starts_with(id)).count(), 1);
    }
}

#[test]
fn three_lifting_paths_are_clear_from_ground_to_ceiling_and_have_no_invisible_floors() {
    let p = warehouse();
    let s = p.layout.staircase.as_ref().unwrap();
    assert_eq!(s.cargo_wells.len(), 3);
    for y in [-9., 0., 9.] {
        let well = s
            .cargo_wells
            .iter()
            .find(|w| close(w.min[1] + w.max[1], 2. * y))
            .unwrap();
        let lane = BoxCollider {
            min: [-2.49, y - 1.12, 0.001],
            max: [2.49, y + 1.12, well.max[2] - 0.001],
        };
        for shape in p.colliders.iter().chain(&p.support_colliders) {
            assert!(
                (0..3).any(|i| shape.min[i] >= lane.max[i] || shape.max[i] <= lane.min[i]),
                "{shape:?} in {lane:?}"
            );
        }
        assert!(
            p.support_colliders
                .iter()
                .any(|b| close(b.max[2], 0.) && b.min[1] < y && b.max[1] > y)
        );
        assert!(
            p.colliders
                .iter()
                .any(|b| close(b.min[2], well.max[2]) && b.min[1] < y && b.max[1] > y)
        );
        for part in &p.lods[0].parts {
            if !matches!(
                part.material,
                MaterialSlot::Floor | MaterialSlot::Ceiling | MaterialSlot::Timber
            ) {
                continue;
            }
            for tri in part.mesh.indices.chunks_exact(3) {
                assert!(
                    (0..3).any(|axis| {
                        tri.iter()
                            .all(|&i| part.mesh.positions[i as usize][axis] <= lane.min[axis])
                            || tri
                                .iter()
                                .all(|&i| part.mesh.positions[i as usize][axis] >= lane.max[axis])
                    }),
                    "mesh crosses lift path at {y}"
                );
            }
        }
    }
}

#[test]
fn every_frame_has_two_full_height_posts_and_a_beam_at_each_ceiling() {
    let p = warehouse();
    let top = p.layout.staircase.as_ref().unwrap().opening.max[2];
    for y in [-11.25, -6.75, -2.25, 2.25, 6.75, 11.25] {
        let at_frame = |b: &&BoxCollider| close(b.min[1] + b.max[1], 2. * y);
        for x in [-2.68, 2.68] {
            assert!(p.colliders.iter().filter(at_frame).any(|b| {
                close(b.min[0], x - 0.18)
                    && close(b.max[0], x + 0.18)
                    && close(b.min[2], 0.)
                    && close(b.max[2], top)
            }));
        }
        for z in [3.375, 6.975, top] {
            assert!(p.colliders.iter().filter(at_frame).any(|b| {
                b.min[0] < -5. && b.max[0] > 5. && close(b.max[2], z) && close(b.min[2], z - 0.38)
            }));
        }
    }
}

#[test]
fn invalid_warehouse_edits_report_a_problem_instead_of_blocking_a_hoist() {
    let mut r = recipe();
    r.staircase.width = 1.2;
    assert!(stairs::resolve(&r).is_err());
    let mut r = recipe();
    r.warehouse.as_mut().unwrap().goods_doors[1] = "missing".into();
    assert!(stairs::resolve(&r).is_err());
    let mut r = recipe();
    r.width = 7.;
    assert!(stairs::resolve(&r).is_err());
}

#[cfg(feature = "bevy")]
#[test]
fn walk_the_alternating_flights_and_return_at_every_lod() {
    use bevy::prelude::*;
    use island_building::{
        interaction::BuildingInstance,
        render::{bevy_to_native, compile_building, native_to_bevy},
    };
    let source = std::sync::Arc::new(warehouse());
    let s = source.layout.staircase.as_ref().unwrap();
    assert!(s.turn_landings.is_empty() && s.stairwell.is_none());
    assert_eq!(s.risers_per_flight, 20);
    let path = [[-3.1, 1.6], [3.1, 1.6], [3.1, -1.6], [-3.1, -1.6]];
    let compiled = compile_building(
        source,
        &mut Assets::default(),
        &mut Assets::default(),
        &mut Assets::default(),
    );
    let mut instance = BuildingInstance::new(compiled, "warehouse".into());
    let root = GlobalTransform::IDENTITY;
    for lod in 0..3 {
        instance.current_lod = lod;
        let mut height = 0.025;
        for (a, b) in path
            .windows(2)
            .map(|p| (p[0], p[1]))
            .chain(path.windows(2).rev().map(|p| (p[1], p[0])))
        {
            for step in 0..=155_u16 {
                let t = f32::from(step) / 155.;
                let point =
                    native_to_bevy([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, height]);
                let support = instance
                    .support_capsule_point(&root, point, 0.26, 0.28)
                    .unwrap();
                let next = support + Vec3::Y * 0.025;
                let feet = bevy_to_native(next);
                assert!(
                    (feet[2] - height).abs() < 0.20
                        && !instance.blocks_capsule(&root, next, 0.28, 1.8),
                    "LOD{lod} blocked at {feet:?}"
                );
                height = feet[2];
            }
            let expected = if b[0] > 0. {
                3.6
            } else if b[1] < 0. {
                7.2
            } else {
                0.
            };
            assert!(close(height, expected + 0.025));
        }
    }
}
