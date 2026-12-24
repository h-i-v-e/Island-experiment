use island_building::{
    BuildingMesh, BuildingRecipe, Facade, MaterialSlot, WallStyle, generate, geometry::chimney,
};

#[test]
fn every_floor_has_an_open_fireplace_and_hearth_under_one_roof_stack_on_each_facade() {
    for facade in Facade::ALL {
        for storeys in [2, 3, 6] {
            let mut recipe = BuildingRecipe::procedural(12., 10.);
            recipe.storeys = storeys;
            recipe.wall_height = 2.4;
            recipe.atlas_size = 128;
            recipe.walls.style = WallStyle::WattleAndDaub;
            recipe.chimney.as_mut().unwrap().facade = facade;
            let prototype = generate(&recipe).unwrap();
            let c = recipe.chimney.as_ref().unwrap();
            let room = prototype
                .layout
                .staircase
                .as_ref()
                .unwrap()
                .stairwell
                .as_ref()
                .unwrap();
            let normal = facade.normal();
            let axis = usize::from(normal[1].abs() > 0.5);
            let edge = if normal[axis] > 0. {
                room.bounds.max[axis]
            } else {
                -room.bounds.min[axis]
            };
            let distance = [recipe.width, recipe.depth][axis] * 0.5 - recipe.wall_thickness - edge;
            assert!(distance >= c.depth + c.hearth_depth + 0.66 - 0.00001);
            let slab = &prototype.lods[0]
                .parts
                .iter()
                .find(|p| p.material == MaterialSlot::StoneSlab)
                .unwrap()
                .mesh;
            let chimney_mesh = &prototype.lods[0]
                .parts
                .iter()
                .find(|p| p.material == MaterialSlot::Chimney)
                .unwrap()
                .mesh;
            for storey in 0..storeys {
                let hearth = chimney::hearth_bounds_on_floor(&recipe, storey).unwrap();
                assert!(prototype.colliders.contains(&hearth));
                assert!(
                    slab.positions
                        .iter()
                        .any(|p| (0..3).all(|i| (p[i] - hearth.max[i]).abs() < 0.00001))
                );
                let target = chimney::fireplace_centre_on_floor(&recipe, storey).unwrap();
                assert!(
                    !room.bounds.contains(target),
                    "fireplace must belong to the room"
                );
                let origin = facade.point(
                    &recipe,
                    c.offset,
                    target[2],
                    recipe.wall_thickness + c.depth + 0.4,
                );
                let hit = prototype
                    .colliders
                    .iter()
                    .filter_map(|b| b.ray_hit(origin, normal, 3.))
                    .min_by(f32::total_cmp)
                    .unwrap();
                assert!(
                    (hit - 0.4 - c.firebox_depth).abs() < 0.0001,
                    "floor {storey}: unobstructed firebox depth {hit}"
                );
                assert_fittings(&prototype, storey);
            }
            assert!(chimney::hearth_bounds_on_floor(&recipe, storeys).is_none());
            let top = chimney::stack_bounds(&recipe).unwrap().max[2];
            assert_shared_stack_cap(chimney_mesh, top);
            assert!(
                prototype.lods[1..]
                    .iter()
                    .flat_map(|lod| &lod.parts)
                    .all(|p| !matches!(p.material, MaterialSlot::Firebox | MaterialSlot::Marble))
            );
        }
    }
}

fn assert_fittings(building: &island_building::BuildingPrototype, storey: u8) {
    let recipe = &building.recipe;
    let c = recipe.chimney.as_ref().unwrap();
    let floor = recipe.floor_height(storey);
    let front = recipe.wall_thickness + c.depth;
    let point = |u, v, z| c.facade.point(recipe, c.offset + u, floor + z, v);
    let has_vertex = |slot, at: [f32; 3]| {
        let mesh = &building.lods[0]
            .parts
            .iter()
            .find(|p| p.material == slot)
            .unwrap()
            .mesh;
        mesh.positions
            .iter()
            .any(|p| (0..3).all(|i| (p[i] - at[i]).abs() < 0.0001))
    };
    for sign in [-1., 1.] {
        let side = sign * c.width * 0.5;
        let hood = c.hearth_height + c.firebox_height + 0.18;
        assert!(has_vertex(MaterialSlot::Interior, point(side, front, hood)));
        let corner = point(side, front, recipe.wall_height);
        let plaster = &building.lods[0]
            .parts
            .iter()
            .find(|p| p.material == MaterialSlot::Interior)
            .unwrap()
            .mesh;
        assert!(
            plaster.positions.iter().any(|p| {
                (p[0] - corner[0]).hypot(p[1] - corner[1]) < 0.0001
                    && (corner[2] - 0.0001..=corner[2] + recipe.floor_thickness + 0.0001)
                        .contains(&p[2])
            }),
            "plaster reaches ceiling on floor {storey}"
        );
        let trim = point(side + sign * 0.032, front + 0.032, c.hearth_height + 0.042);
        assert!(
            has_vertex(MaterialSlot::Trim, trim),
            "missing hearth trim at {trim:?}"
        );
        let shelf = hood + 0.06;
        for v in [recipe.wall_thickness, front + 0.20] {
            assert!(has_vertex(
                MaterialSlot::Marble,
                point(side + sign * 0.20, v, shelf)
            ));
        }
        let middle = point(side + sign * 0.15, front - c.depth * 0.5, shelf - 0.05);
        assert!(building.colliders.iter().any(|b| b.contains(middle)));
    }
    let grate = point(0., front - c.firebox_depth * 0.5, c.hearth_height + 0.12);
    assert!(building.colliders.iter().any(|b| b.contains(grate)));
    assert!(has_vertex(
        MaterialSlot::Firebox,
        point(
            0.013,
            front - c.firebox_depth * 0.18,
            c.hearth_height + 0.13
        )
    ));
}

fn assert_shared_stack_cap(mesh: &BuildingMesh, top: f32) {
    let cap_triangles = mesh
        .indices
        .chunks_exact(3)
        .filter(|triangle| {
            triangle.iter().all(|&index| {
                let index = index as usize;
                (mesh.positions[index][2] - top).abs() < 0.00001 && mesh.normals[index][2] > 0.5
            })
        })
        .count();
    assert_eq!(
        cap_triangles, 8,
        "one four-sided stone cap around the open flue"
    );
}

#[test]
fn saved_fireplaces_keep_their_dimensions_and_fit_the_shelf_to_the_hearth() {
    let mut recipe = BuildingRecipe::hut();
    recipe.atlas_size = 128;
    let c = recipe.chimney.as_mut().unwrap();
    c.depth = 0.6;
    c.firebox_depth = 0.42;
    c.firebox_height = 0.85;
    c.hearth_height = 0.15;
    c.hearth_depth = 0.1;
    let p = generate(&recipe).unwrap();
    assert_eq!(p.recipe.chimney, recipe.chimney);
    let hearth = chimney::hearth_bounds(&recipe).unwrap();
    let marble = &p.lods[0]
        .parts
        .iter()
        .find(|part| part.material == MaterialSlot::Marble)
        .unwrap()
        .mesh;
    // The north wall faces the room towards -Y. The top shelf reaches the
    // front of this shallow apron and wraps all the way back to the wall.
    let edge = marble
        .positions
        .iter()
        .map(|v| v[1])
        .fold(f32::INFINITY, f32::min);
    assert!((edge - hearth.min[1]).abs() < 0.0001);
    assert!(
        marble
            .positions
            .iter()
            .any(|p| (p[1] - hearth.max[1]).abs() < 0.0001)
    );
    assert!(p.materials.iter().any(|m| m.slot == MaterialSlot::Marble));
}

#[test]
fn manually_placing_the_stairwell_on_the_chimney_wall_is_rejected() {
    let mut recipe = BuildingRecipe::procedural(12., 10.);
    recipe.storeys = 3;
    recipe.staircase.axis = island_building::StairAxis::X;
    recipe.staircase.position = Some([0., 3.5]);
    let error = island_building::stairs::resolve(&recipe).unwrap_err();
    assert!(error.to_string().contains("staircase"));
    recipe.chimney = None;
    assert!(island_building::stairs::resolve(&recipe).is_ok());
}
