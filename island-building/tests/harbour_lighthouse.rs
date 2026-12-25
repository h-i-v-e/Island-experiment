use island_building::{
    BuildingLod, BuildingMesh, BuildingPrototype, BuildingRecipe, MaterialSlot, generate, validate,
};
use std::sync::OnceLock;

fn tower() -> &'static BuildingPrototype {
    static TOWER: OnceLock<BuildingPrototype> = OnceLock::new();
    TOWER.get_or_init(|| generate(&BuildingRecipe::harbour_lighthouse()).expect("harbour tower"))
}

fn mesh(lod: &BuildingLod, slot: MaterialSlot) -> &BuildingMesh {
    &lod.parts
        .iter()
        .find(|part| part.material == slot)
        .expect("required mesh")
        .mesh
}

#[test]
fn south_portal_is_fixed_and_the_tower_is_solid() {
    let t = tower();
    validate(&t.recipe).unwrap();
    assert!(t.doors.is_empty() && t.stair_colliders.is_empty());
    assert!(t.layout.staircase.is_none() && t.layout.room_count == 0);
    let [x, y, z] = t.layout.entrance;
    assert!(x.abs() < 0.001 && z.abs() < 0.001 && (y + 2.42).abs() < 0.01);
    let timber = mesh(&t.lods[0], MaterialSlot::Door);
    assert_eq!(timber.triangle_count(), 2);
    assert!(timber.positions.iter().all(|p| (p[1] - y).abs() < 0.001));
    assert!(timber.normals.iter().all(|n| n[1] < -0.999));
    let solid = |point| t.colliders.iter().any(|c| c.contains(point));
    assert!(solid([0., y, 1.]) && solid([0., 0., 1.]));
    assert!(!solid([0., -2.8, 1.]) && !solid([2.25, -2.25, 1.]));
    assert!((t.layout.bounds_max[2] - 12.).abs() < 0.001);
}

#[test]
fn real_window_reveals_leave_the_lantern_as_the_only_glass() {
    let t = tower();
    let r = &t.recipe;
    let wall_x = -t.layout.entrance[1] + 0.12;
    let back_x = wall_x - r.wall_thickness;
    let window = r.opening_defaults.window;
    for lod in &t.lods[..2] {
        assert!(
            lod.parts
                .iter()
                .all(|part| part.material != MaterialSlot::WindowProxy)
        );
        let shadow = mesh(lod, MaterialSlot::Interior);
        for z in [window.sill, window.sill + window.height] {
            assert!(
                shadow
                    .positions
                    .iter()
                    .any(|p| (p[0] - back_x).abs() < 0.001
                        && (p[1] - window.width / 2.).abs() < 0.001
                        && (p[2] - z).abs() < 0.001)
            );
            let lining = mesh(lod, MaterialSlot::Trim);
            for x in [back_x, wall_x] {
                assert!(lining.positions.iter().any(|p| (p[0] - x).abs() < 0.001
                    && (p[1] - window.width / 2.).abs() < 0.001
                    && (p[2] - z).abs() < 0.001));
            }
        }
    }

    let glass = mesh(&t.lods[0], MaterialSlot::Glass);
    assert_eq!(glass.triangle_count(), 20);
    for (p, n) in glass.positions.iter().zip(&glass.normals) {
        assert!((p[0] * n[0] + p[1] * n[1] - 1.32).abs() < 0.001);
        assert!((p[2] - 9.72).abs() < 0.001 || (p[2] - 11.12).abs() < 0.001);
    }
    for lod in &t.lods[1..] {
        assert_eq!(mesh(lod, MaterialSlot::Glass), glass);
    }
}

#[test]
fn distance_mesh_preserves_the_silhouette_and_two_draws() {
    let t = tower();
    let [near, middle, far] = t.lods.each_ref().map(BuildingLod::triangle_count);
    assert!(
        near > middle && middle > far && far < 350,
        "{near} / {middle} / {far}"
    );
    assert_eq!(t.lods[2].parts.len(), 2);
    assert!(mesh(&t.lods[2], MaterialSlot::Atlas).triangle_count() > 0);
    for lod in &t.lods {
        let vertices = lod.parts.iter().flat_map(|part| &part.mesh.positions);
        assert!(vertices.clone().all(|&p| t.layout.contains(p, 0.001)));
        assert!(vertices.map(|p| p[2]).any(|z| (z - 12.).abs() < 0.001));
    }
}

#[test]
fn sealed_tower_rules_do_not_apply_to_other_buildings() {
    let mut r = BuildingRecipe::harbour_lighthouse();
    r.openings = BuildingRecipe::hut().openings;
    assert!(validate(&r).is_err());
    r.openings.clear();
    r.depth += 1.;
    assert!(validate(&r).is_err());
    r.depth = r.width;
    r.opening_defaults.window.width = 1.0;
    assert!(validate(&r).is_err());
    let mut ordinary = BuildingRecipe::hut();
    ordinary.openings.clear();
    assert!(validate(&ordinary).is_err());
}
