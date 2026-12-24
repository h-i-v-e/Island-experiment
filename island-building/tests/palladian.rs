use island_building::{
    BuildingLod, BuildingPrototype, BuildingRecipe, Facade, MaterialSlot, OpeningKind, RoofKind,
    collision::BoxCollider, generate, geometry::foundation, openings, terrain_support, validate,
};

const TOLERANCE: f32 = 0.001;

#[test]
fn old_recipes_keep_their_shape_without_a_palladian_section() {
    let recipe: BuildingRecipe = serde_json::from_str(include_str!("../recipes/hut.json")).unwrap();
    assert!(recipe.palladian.is_none());
    let serialized = serde_json::to_value(&recipe).unwrap();
    assert!(serialized.get("palladian").is_none());
    assert_eq!(
        serde_json::from_value::<BuildingRecipe>(serialized).unwrap(),
        recipe
    );
}

#[test]
fn civic_and_palace_presets_keep_a_walkable_portico_at_every_lod() {
    for (mut recipe, expected_columns) in [
        (BuildingRecipe::palladian(), 4),
        (BuildingRecipe::palladian_palace(), 6),
    ] {
        recipe.atlas_size = 128;
        assert_eq!(recipe.roof.kind, RoofKind::Hip);
        let restored: BuildingRecipe =
            serde_json::from_slice(&serde_json::to_vec(&recipe).unwrap()).unwrap();
        assert_eq!(restored, recipe);
        validate(&restored).unwrap();

        let prototype = generate(&restored).unwrap();
        assert_eq!(prototype.layout.storeys, recipe.storeys);
        assert!(prototype.layout.entrance[0].abs() < TOLERANCE);
        assert_portico(&prototype, expected_columns);
    }
}

#[test]
fn both_presets_match_the_warehouse_brick_and_frame_the_slate_in_timber() {
    fn wall(p: &BuildingPrototype) -> &island_building::MaterialTexture {
        p.materials
            .iter()
            .find(|m| m.slot == MaterialSlot::Wall)
            .unwrap()
    }
    let mut warehouse: BuildingRecipe =
        serde_json::from_str(include_str!("../recipes/dockyard-warehouse.json")).unwrap();
    warehouse.atlas_size = 128;
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("recipes");
    let warehouse = island_building::generate_with_base(&warehouse, &base).unwrap();
    let brick = wall(&warehouse);
    for mut recipe in [
        BuildingRecipe::palladian(),
        BuildingRecipe::palladian_palace(),
    ] {
        recipe.atlas_size = 128;
        let building = generate(&recipe).unwrap();
        let material = wall(&building);
        assert!(
            material.albedo == brick.albedo
                && material.normal == brick.normal
                && material.masks == brick.masks
        );
        assert_eq!(
            material.physical_size.map(f32::to_bits),
            brick.physical_size.map(f32::to_bits)
        );
        for (level, lod) in building.lods.iter().enumerate() {
            assert_slate_edges(lod, &recipe, level);
            if level < 2 {
                let stone = &lod
                    .parts
                    .iter()
                    .find(|p| p.material == MaterialSlot::StoneSlab)
                    .unwrap()
                    .mesh;
                for x in [-1., 1.] {
                    for y in [-1., 1.] {
                        assert!(has_vertex(
                            stone,
                            [
                                x * (recipe.width * 0.5 + 0.03),
                                y * (recipe.depth * 0.5 + 0.03),
                                0.008
                            ]
                        ));
                    }
                }
            }
        }
    }
}

fn assert_slate_edges(lod: &BuildingLod, r: &BuildingRecipe, level: usize) {
    let mesh = |slot| &lod.parts.iter().find(|p| p.material == slot).unwrap().mesh;
    let wood = mesh(MaterialSlot::Fascia);
    let slate = mesh(MaterialSlot::Roof);
    let overhang = r.roof.overhang;
    for facade in Facade::ALL {
        let corner = |outset: f32| facade.point(r, facade.length(r) * 0.5 + outset, 0., -outset);
        let at = |p: &[f32; 3], extent: f32| {
            (0..2).all(|i| (p[i] - corner(extent)[i]).abs() < TOLERANCE)
        };
        assert!(
            wood.positions
                .iter()
                .zip(&wood.normals)
                .any(|(p, n)| at(p, overhang - 0.025) && n[2] < -0.8)
        );
        let (low, high) = slate
            .positions
            .iter()
            .filter(|p| at(p, overhang))
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), p| {
                (a.min(p[2]), b.max(p[2]))
            });
        assert!((high - low - if level == 0 { 0.018 } else { 0.008 }).abs() < TOLERANCE);
    }
    let style = r.palladian.unwrap();
    let front = -r.depth * 0.5 - style.portico_depth;
    assert!(
        wood.positions
            .iter()
            .any(|p| p[1] < front && p[0].abs() < TOLERANCE)
    );
}

#[test]
fn old_palladian_documents_do_not_gain_brick_or_timber_by_default() {
    let mut old = serde_json::to_value(BuildingRecipe::palladian()).unwrap();
    old["palladian"]
        .as_object_mut()
        .unwrap()
        .remove("brick_walls");
    old["roof"].as_object_mut().unwrap().remove("timber_edges");
    let loaded: BuildingRecipe = serde_json::from_value(old).unwrap();
    assert!(!loaded.palladian.unwrap().brick_walls);
    assert!(!loaded.roof.timber_edges);
}

#[test]
fn portico_clears_the_upper_windows_and_meets_the_hip_at_every_lod() {
    let mut steep = BuildingRecipe::palladian();
    // Saved recipes can still have an independent rise. The pediment wins.
    steep.roof.rise = 5.;
    steep.roof.thickness = 0.42;
    steep.roof.overhang = 0.;
    steep.palladian.as_mut().unwrap().pediment_rise = 0.8;
    let mut deep = BuildingRecipe::palladian_palace();
    deep.depth = 40.;
    deep.palladian.as_mut().unwrap().portico_width_ratio = 0.7;
    deep.palladian.as_mut().unwrap().pediment_rise = 0.8;
    for mut recipe in [
        BuildingRecipe::palladian(),
        BuildingRecipe::palladian_palace(),
        steep,
        deep,
    ] {
        recipe.atlas_size = 128;
        let building = generate(&recipe).unwrap();
        let recipe = &building.recipe;
        let style = recipe.palladian.unwrap();
        let half = recipe.width * style.portico_width_ratio * 0.5;
        let wall = -recipe.depth * 0.5;
        let front = wall - style.portico_depth;
        let head = recipe
            .openings
            .iter()
            .filter(|o| {
                o.facade == Facade::South
                    && o.storey + 1 == recipe.storeys
                    && o.offset.abs() - o.width * 0.5 < half
            })
            .map(|o| recipe.floor_height(o.storey) + o.sill + o.height)
            .max_by(f32::total_cmp)
            .unwrap();
        for lod in &building.lods {
            let underside = positions(lod)
                .filter(|[_, y, z]| *y < front + 0.05 && *z > 1.)
                .map(|p| p[2])
                .min_by(f32::total_cmp)
                .unwrap();
            assert!(
                underside > head + 0.07,
                "beam at {underside} covers window at {head}"
            );
            assert_frieze(lod, recipe, front);
            assert_roof_valleys(lod, recipe, half, wall);
        }
    }
}

fn assert_frieze(lod: &BuildingLod, recipe: &BuildingRecipe, front: f32) {
    let wall = &lod
        .parts
        .iter()
        .find(|part| part.material == MaterialSlot::Wall)
        .unwrap()
        .mesh;
    let band = |normal: [f32; 3], distance: f32| {
        wall.positions
            .iter()
            .zip(&wall.normals)
            .filter(|(p, n)| {
                n[0] * normal[0] + n[1] * normal[1] > 0.999
                    && p[2] > recipe.eaves_height()
                    && (p[0] * normal[0] + p[1] * normal[1] - distance).abs() < TOLERANCE
            })
            .map(|(p, _)| p[2])
            .fold([f32::INFINITY, f32::NEG_INFINITY], |[lo, hi], z| {
                [lo.min(z), hi.max(z)]
            })
    };
    let [low, high] = band(Facade::South.normal(), -front - 0.08);
    assert!(high > low);
    for facade in Facade::ALL {
        let distance = facade.point(recipe, 0., 0., 0.);
        let [a, b] = band(facade.normal(), distance[0].abs() + distance[1].abs());
        assert!(
            (a - low).abs() < TOLERANCE && (b - high).abs() < TOLERANCE,
            "{facade:?}"
        );
    }
}

fn assert_roof_valleys(lod: &BuildingLod, recipe: &BuildingRecipe, half: f32, wall: f32) {
    let roof = &lod
        .parts
        .iter()
        .find(|p| p.material == MaterialSlot::Roof)
        .unwrap()
        .mesh;
    let run = recipe.depth.min(recipe.width) * 0.5;
    let ridge = roof
        .positions
        .iter()
        .filter(|p| p[1] >= 0.)
        .map(|p| p[2])
        .max_by(f32::total_cmp)
        .unwrap();
    let rise = recipe.palladian.unwrap().pediment_rise;
    assert!((recipe.roof.rise - rise).abs() < TOLERANCE);
    assert!(
        roof.positions.iter().any(|p| p[1] < wall - 1.
            && p[0].abs() < TOLERANCE
            && (p[2] - ridge).abs() < TOLERANCE),
        "pediment and main ridge differ"
    );
    let projection = if recipe.roof.timber_edges {
        recipe.roof.overhang
    } else {
        0.
    };
    if recipe.roof.timber_edges {
        assert_fascia_joins(lod, recipe, half, ridge);
        // No course from the south pitch may continue across the valley
        // into the portico, even where the canopy hides most of the roof.
        for ([x, y, _], normal) in roof.positions.iter().zip(&roof.normals) {
            if normal[2] > 0.8 && normal[1] < -0.001 {
                let boundary = half * (1. - (y - wall) / run);
                assert!(
                    x.abs() + TOLERANCE >= boundary,
                    "slate crosses valley at ({x}, {y})"
                );
            }
        }
    }
    let on_hip = |[_, y, z]: [f32; 3]| {
        let inset = y - wall;
        let height = ridge - rise * (1. - inset / run);
        inset >= -projection - TOLERANCE
            && inset <= run + TOLERANCE
            && (z - height).abs() < TOLERANCE
    };
    // Both slopes must meet all the way out to the projecting tile edge.
    let outer = half + projection * half / run;
    for side in [-outer, outer] {
        assert!(
            roof.indices.chunks_exact(3).any(|tri| {
                let normal = roof.normals[tri[0] as usize];
                let points = [tri[0], tri[1], tri[2]].map(|i| roof.positions[i as usize]);
                normal[2] > 0.
                    && normal[0] * side > 0.
                    && points
                        .iter()
                        .any(|p| (p[0] - side).abs() < TOLERANCE && on_hip(*p))
                    && points.iter().any(|p| p[0].abs() < TOLERANCE && on_hip(*p))
            }),
            "missing valley between portico edge {side} and ridge"
        );
    }
}

fn assert_fascia_joins(lod: &BuildingLod, recipe: &BuildingRecipe, half: f32, ridge: f32) {
    let fascia = &lod
        .parts
        .iter()
        .find(|p| p.material == MaterialSlot::Fascia)
        .unwrap()
        .mesh;
    let run = recipe.width.min(recipe.depth) * 0.5;
    let projection = (recipe.roof.overhang - 0.025).max(0.);
    let y = -recipe.depth * 0.5 - projection;
    let x = half * (1. + projection / run);
    let height = ridge - recipe.roof.rise * (1. + projection / run);
    for side in [-1., 1.] {
        for z in [height - recipe.roof.thickness, height - 0.008] {
            let point = [side * x, y, z];
            for (axis, sign) in [(0, side), (1, -1.)] {
                assert!(
                    fascia.positions.iter().zip(&fascia.normals).any(|(p, n)| {
                        n[axis] * sign > 0.999
                            && (0..3).all(|i| (p[i] - point[i]).abs() < TOLERANCE)
                    }),
                    "missing fascia on axis {axis} at {point:?}"
                );
            }
        }
    }
    // Neither wing's front board can run through the portico.
    for tri in fascia.indices.chunks_exact(3) {
        if fascia.normals[tri[0] as usize][1] < -0.999
            && (fascia.positions[tri[0] as usize][1] - y).abs() < TOLERANCE
        {
            let side = fascia.positions[tri[0] as usize][0].signum();
            assert!(
                tri.iter()
                    .all(|&i| fascia.positions[i as usize][0] * side >= x - TOLERANCE)
            );
        }
    }
}

#[test]
fn wider_doors_omit_only_conflicting_ground_windows_without_moving_the_bays() {
    for mut recipe in [
        BuildingRecipe::palladian(),
        BuildingRecipe::palladian_palace(),
    ] {
        recipe.atlas_size = 128;
        let original = generate(&recipe).unwrap();
        recipe.opening_defaults.door.width = 4.;
        let wide = generate(&recipe).unwrap();
        let slots = openings::generated_slots(&recipe).unwrap();
        let windows = |o: &&island_building::OpeningRecipe| o.kind == OpeningKind::Window;
        let mut omitted = 0;
        for before in original.recipe.openings.iter().filter(windows) {
            let after = wide.recipe.openings.iter().find(|o| o.id == before.id);
            if before.facade == Facade::South
                && before.storey == 0
                && before.offset.abs() < 2. + before.width * 0.5 + 0.14
            {
                assert!(after.is_none());
                assert!(
                    slots.iter().any(|o| o.id == before.id),
                    "missing editor slot"
                );
                omitted += 1;
            } else {
                assert!((before.offset - after.unwrap().offset).abs() < TOLERANCE);
            }
        }
        assert_eq!(omitted, 2);
        for building in [&original, &wide] {
            for opening in building.recipe.openings.iter().filter(windows) {
                let bay = opening.id.split("-storey-").next().unwrap();
                for storey in 1..recipe.storeys {
                    let id = format!("{bay}-storey-{storey}");
                    let upper = building
                        .recipe
                        .openings
                        .iter()
                        .find(|o| o.id == id)
                        .unwrap();
                    assert_eq!(opening.facade, upper.facade);
                    assert!((opening.offset - upper.offset).abs() < TOLERANCE, "{id}");
                }
            }
        }
    }
}

#[test]
fn palladian_entrances_have_two_operable_leaves_and_plaster_above_every_floor() {
    let mut legacy_palace = BuildingRecipe::palladian_palace();
    legacy_palace.materials.ceiling = [0.74, 0.69, 0.59];
    for mut recipe in [BuildingRecipe::palladian(), legacy_palace] {
        recipe.atlas_size = 128;
        let building = generate(&recipe).unwrap();
        assert_entrance_leaves(&building);
        assert_plaster_ceilings(&building);
    }
}

fn assert_entrance_leaves(building: &BuildingPrototype) {
    let opening = building
        .recipe
        .openings
        .iter()
        .find(|o| o.id == "auto-door-south")
        .unwrap();
    let mut leaves = building.doors.iter().filter(|door| door.exterior);
    let left = leaves.next().unwrap();
    let right = leaves.next().unwrap();
    assert!(leaves.next().is_none());
    assert_eq!(left.id, opening.id);
    assert_ne!(right.id, left.id);
    assert!((left.width - right.width).abs() < TOLERANCE);
    let seam = right.hinge[0] - right.width - (left.hinge[0] + left.width);
    assert!((0.001..0.009).contains(&seam));
    for (side, door) in [(-1., left), (1., right)] {
        assert!((door.hinge[0] - side * opening.width * 0.5).abs() < 0.005);
        assert!(side * door.swing_angle < 0.);
        assert!(!door.hardware_mesh.indices.is_empty());
        let threshold = [side * opening.width * 0.25, door.hinge[1], 0.02];
        assert!(
            door.collider_at(0.)
                .intersects_capsule(threshold, 0.28, 1.8)
        );
        for leaf in [left, right] {
            assert!(
                !leaf
                    .collider_at(leaf.swing_angle)
                    .intersects_capsule(threshold, 0.28, 1.8)
            );
        }
    }

    let proxy = &building.lods[1]
        .parts
        .iter()
        .find(|part| part.material == MaterialSlot::Door)
        .unwrap()
        .mesh;
    assert!(
        proxy.indices.chunks_exact(3).all(|tri| {
            let xs = [tri[0], tri[1], tri[2]].map(|i| proxy.positions[i as usize][0]);
            xs.iter().all(|x| *x < 0.) || xs.iter().all(|x| *x > 0.)
        }),
        "each middle-distance panel belongs to just one leaf"
    );
}

fn assert_plaster_ceilings(building: &BuildingPrototype) {
    let material = |slot| {
        building
            .materials
            .iter()
            .find(|map| map.slot == slot)
            .unwrap()
    };
    let ceiling = material(MaterialSlot::Ceiling);
    let white = &ceiling.albedo[..4];
    assert!(white[0] >= 240 && white[0] == white[1] && white[1] == white[2]);
    assert!(ceiling.albedo.chunks_exact(4).all(|pixel| pixel == white));
    assert!(
        ceiling
            .normal
            .chunks_exact(4)
            .all(|pixel| pixel == [128, 128, 255, 255])
    );
    let floor = material(MaterialSlot::Floor);
    assert!(
        floor
            .albedo
            .chunks_exact(4)
            .any(|pixel| pixel != &floor.albedo[..4])
    );
    let mesh = &building.lods[0]
        .parts
        .iter()
        .find(|part| part.material == MaterialSlot::Ceiling)
        .unwrap()
        .mesh;
    for storey in 0..building.recipe.storeys {
        let top = building.recipe.floor_height(storey) + building.recipe.wall_height;
        assert!(
            mesh.positions
                .iter()
                .zip(&mesh.normals)
                .any(|(p, n)| n[2] < -0.99 && (p[2] - top).abs() < 0.1)
        );
    }
}

fn has_vertex(mesh: &island_building::BuildingMesh, point: [f32; 3]) -> bool {
    mesh.positions
        .iter()
        .any(|p| (0..3).all(|i| (p[i] - point[i]).abs() < TOLERANCE))
}

#[test]
fn inside_window_casings_are_wider_than_the_exterior_on_every_storey() {
    for mut recipe in [
        BuildingRecipe::palladian(),
        BuildingRecipe::palladian_palace(),
    ] {
        recipe.atlas_size = 128;
        let building = generate(&recipe).unwrap();
        let trim = &building.lods[0]
            .parts
            .iter()
            .find(|p| p.material == MaterialSlot::Trim)
            .unwrap()
            .mesh;
        for window in building
            .recipe
            .openings
            .iter()
            .filter(|o| o.kind == OpeningKind::Window)
        {
            let sill = recipe.floor_height(window.storey) + window.sill;
            let top = sill + window.height;
            for side in [-1., 1.] {
                let corner = |width, z, depth| {
                    window.facade.point(
                        &recipe,
                        window.offset + side * (window.width * 0.5 + width),
                        z,
                        depth,
                    )
                };
                for point in [
                    corner(0.065, top + 0.065, -0.03),
                    corner(0.10, top + 0.10, recipe.wall_thickness + 0.034),
                    corner(0.115, sill - 0.008, recipe.wall_thickness + 0.055),
                ] {
                    assert!(
                        has_vertex(trim, point),
                        "missing trim on {} at {point:?}",
                        window.id
                    );
                }
            }
        }
    }
}

#[test]
fn skirting_and_scotia_follow_the_occupied_side_of_each_storey() {
    for mut recipe in [
        BuildingRecipe::palladian(),
        BuildingRecipe::palladian_palace(),
    ] {
        recipe.atlas_size = 128;
        let building = generate(&recipe).unwrap();
        let mesh = |slot| {
            &building.lods[0]
                .parts
                .iter()
                .find(|p| p.material == slot)
                .unwrap()
                .mesh
        };
        let skirting = mesh(MaterialSlot::Trim);
        let scotia = mesh(MaterialSlot::Ceiling);
        let south = -recipe.depth * 0.5 + recipe.wall_thickness;
        let east = recipe.width * 0.5 - recipe.wall_thickness;
        for storey in 0..recipe.storeys {
            let floor = recipe.floor_height(storey);
            let ceiling = floor + recipe.wall_height
                - if storey + 1 == recipe.storeys {
                    0.08
                } else {
                    0.
                };
            for side in [-1., 1.] {
                assert!(has_vertex(
                    skirting,
                    [side * (east - 0.032), south + 0.032, floor]
                ));
                assert!(has_vertex(
                    scotia,
                    [side * (east - 0.18), south + 0.18, ceiling]
                ));
            }
            // Overlapping mitres in the narrow recess beside the civic hall's rear
            // breast would turn the underside of the cove upwards.
            for (point, normal) in scotia.positions.iter().zip(&scotia.normals) {
                if (0.001..0.181).contains(&(ceiling - point[2])) {
                    assert!(normal[2] <= TOLERANCE, "inverted scotia at {point:?}");
                }
            }
        }
        let jamb = recipe.opening_defaults.door.width * 0.5 + 0.07;
        for edge in [-jamb, jamb] {
            assert!(has_vertex(skirting, [edge, south + 0.032, 0.]));
        }
        // A single long board spanning the entrance has no vertices inside it.
        // Inspect whole triangles to catch that case too.
        for tri in skirting.indices.chunks_exact(3) {
            let points = [tri[0], tri[1], tri[2]].map(|i| skirting.positions[i as usize]);
            if points
                .iter()
                .all(|p| p[1] > south && p[1] < south + 0.04 && p[2] <= 0.2)
            {
                assert!(
                    points.iter().all(|p| p[0] >= jamb - TOLERANCE)
                        || points.iter().all(|p| p[0] <= -jamb + TOLERANCE)
                );
            }
        }
    }
}

fn assert_portico(prototype: &BuildingPrototype, expected_columns: usize) {
    let recipe = &prototype.recipe;
    let style = recipe.palladian.as_ref().unwrap();
    let south = -recipe.depth * 0.5;
    let columns: Vec<_> = prototype
        .colliders
        .iter()
        .filter(|bounds| bounds.max[1] < south - 0.05 && bounds.max[2] > 1.8)
        .collect();
    assert_eq!(columns.len(), expected_columns, "{}", recipe.name);
    let landing = foundation::stairs(recipe)
        .find(|stairs| stairs.facade == Facade::South)
        .expect("the main entrance has a landing");
    assert!(landing.width >= recipe.width * style.portico_width_ratio - TOLERANCE);
    for column in &columns {
        let column_center = center(column);
        assert!(column_center[1] < south - style.portico_depth * 0.5);
        assert!(
            landing
                .landing_bounds
                .contains([column_center[0], column_center[1], 0.])
        );
        assert!(columns.iter().any(|other| {
            let opposite = center(other);
            (column_center[0] + opposite[0]).abs() < TOLERANCE
                && (column_center[1] - opposite[1]).abs() < TOLERANCE
                && (column.max[2] - other.max[2]).abs() < TOLERANCE
        }));
    }
    let start = landing.flight_origin[1];
    for step in 0..=10_u8 {
        let approach = start + (south + 0.25 - start) * f32::from(step) / 10.;
        assert!(
            prototype
                .colliders
                .iter()
                .all(|bounds| !bounds.intersects_capsule([0., approach, 0.02], 0.28, 1.8)),
            "blocked approach at y={approach}"
        );
    }
    for (index, lod) in prototype.lods.iter().enumerate() {
        for column in &columns {
            assert!(
                positions(lod).any(|point| (0..2).all(|axis| {
                    (column.min[axis] - 0.12..=column.max[axis] + 0.12).contains(&point[axis])
                }) && point[2] > column.max[2] * 0.5
                    && point[2] <= column.max[2] + 0.12),
                "missing column at {:?} in LOD {index}",
                center(column)
            );
        }
        let outer_portico = south - style.portico_depth * 0.5;
        let column_top = columns[0].max[2];
        assert!(
            positions(lod).any(|point| {
                point[0].abs() < 0.05 && point[1] < outer_portico && point[2] > column_top + 0.1
            }),
            "missing pediment apex in LOD {index}"
        );
        assert!(
            positions(lod)
                .filter(|point| point[1] < outer_portico && point[2] > 0.1)
                .all(|point| prototype.layout.contains(*point, TOLERANCE)),
            "portico falls outside the framing bounds in LOD {index}"
        );
    }
}

fn center(bounds: &BoxCollider) -> [f32; 3] {
    std::array::from_fn(|axis| bounds.min[axis].midpoint(bounds.max[axis]))
}

fn positions(lod: &BuildingLod) -> impl Iterator<Item = &[f32; 3]> {
    lod.parts.iter().flat_map(|part| &part.mesh.positions)
}

#[test]
fn terrain_fit_supports_the_full_landing_and_continues_to_grade() {
    let recipe = BuildingRecipe::palladian();
    let recipe = openings::resolve(&recipe).unwrap();
    let stairs = foundation::stairs(&recipe)
        .find(|stairs| stairs.facade == Facade::South)
        .unwrap();
    let pose = terrain_support::PlacementPose {
        origin: [20., -8., 0.75],
        yaw: 0.65,
    };
    let terrain = |_, y| Some((y - pose.origin[1]) * 0.01);
    let fitted = terrain_support::fit(&recipe, pose, &terrain).unwrap();
    let flight = fitted
        .stairs
        .iter()
        .find(|flight| flight.door_id == stairs.door_id)
        .unwrap();
    assert!(flight.steps > 1);
    assert!(flight.foot[1] < stairs.landing_bounds.min[1]);
    let landing_y = center(&stairs.landing_bounds)[1];
    for x in [-stairs.width * 0.45, stairs.width * 0.45] {
        assert!(
            fitted
                .stair_colliders
                .iter()
                .any(|bounds| { bounds.contains([x, landing_y, stairs.landing_height - 0.01]) })
        );
    }
    let toe_height = fitted
        .stair_colliders
        .iter()
        .filter(|bounds| (bounds.min[1] - flight.foot[1]).abs() < TOLERANCE)
        .map(|bounds| bounds.max[2])
        .max_by(f32::total_cmp)
        .expect("the stair clearance reaches the last tread");
    let [world_x, world_y, world_z] =
        pose.world_point([flight.foot[0], flight.foot[1], toe_height]);
    assert!(world_z <= terrain(world_x, world_y).unwrap() + TOLERANCE);
}

#[test]
fn odd_column_counts_fail_validation_and_generation() {
    let mut recipe = BuildingRecipe::palladian();
    recipe.palladian.as_mut().unwrap().columns = 5;
    assert!(validate(&recipe).is_err());
    assert!(generate(&recipe).is_err());
}

#[test]
fn grand_stair_connects_every_floor_from_both_returns() {
    for floors in 1..=6 {
        let mut recipe = BuildingRecipe::palladian_palace();
        recipe.storeys = floors;
        recipe.atlas_size = 128;
        // Earlier Palladian documents specified an enclosed stair against the north wall.
        recipe.staircase.wall = Some(Facade::North);
        recipe.staircase.enclosed = true;
        let prototype = generate(&recipe).unwrap();
        let marble = prototype
            .materials
            .iter()
            .find(|m| m.slot == island_building::MaterialSlot::Marble);
        assert_eq!(
            prototype.doors.iter().filter(|door| !door.exterior).count(),
            if floors == 1 {
                0
            } else {
                6 * usize::from(floors)
            }
        );
        if floors == 1 {
            assert!(prototype.layout.staircase.is_none() && marble.is_none());
            continue;
        }
        assert!(marble.is_some());
        let stairs = prototype.layout.staircase.as_ref().unwrap();
        assert!(stairs.grand && stairs.stairwell.is_none());
        assert_eq!(stairs.position, [0., 0.]);
        assert_eq!(stairs.axis, island_building::StairAxis::Y);
        assert_eq!(stairs.turn_landings.len(), usize::from(floors - 1));
        let near = stairs.landing_depth;
        let far = near + stairs.run();
        let check_surface = |u, v, z| {
            let feet = stairs.point(u, v, z);
            assert!(
                prototype.support_colliders.iter().any(|b| b.contains([
                    feet[0],
                    feet[1],
                    z - 0.001
                ]) && (b.max[2] - z).abs() < TOLERANCE),
                "missing support at {feet:?}"
            );
            assert!(
                !prototype.colliders.iter().any(|b| b.intersects_capsule(
                    [feet[0], feet[1], z + 0.025],
                    0.12,
                    1.8
                )),
                "blocked above {feet:?}"
            );
        };
        for heights in stairs.floor_heights.windows(2) {
            let [base, upper] = [heights[0], heights[1]];
            let half = base.midpoint(upper);
            for i in 0..stairs.risers_per_flight {
                let along = (f32::from(i) + 0.5) * stairs.going;
                let rise = f32::from(i + 1) * stairs.riser;
                for offset in [-0.65, 0., 0.65] {
                    check_surface(
                        stairs.span() * 0.5 + offset * stairs.width,
                        near + along,
                        base + rise,
                    );
                }
                for u in [stairs.width * 0.5, stairs.span() - stairs.width * 0.5] {
                    check_surface(u, far - along, half + rise);
                }
            }
            for i in 0..=20_u8 {
                let u = stairs.width * 0.5 + (stairs.span() - stairs.width) * f32::from(i) / 20.;
                check_surface(u, far + near * 0.5, half);
                check_surface(u, near * 0.5, upper);
            }
        }
    }
}

#[test]
fn marble_arcades_connect_every_landing_to_the_level_below() {
    let mut compact = BuildingRecipe::palladian();
    compact.staircase.width = 0.9;
    compact.staircase.landing_depth = 0.9;
    for mut recipe in [compact, BuildingRecipe::palladian_palace()] {
        recipe.atlas_size = 128;
        let prototype = generate(&recipe).unwrap();
        let stairs = prototype.layout.staircase.as_ref().unwrap();
        for (level, turning) in stairs.turn_landings.iter().enumerate() {
            let previous = level
                .checked_sub(1)
                .map_or(0., |i| stairs.turn_landings[i].max[2]);
            assert_landing_arcade(&prototype, turning, previous);
            assert_landing_arcade(
                &prototype,
                &stairs.landings[level + 1],
                stairs.floor_heights[level],
            );
        }
    }
}

fn assert_landing_arcade(prototype: &BuildingPrototype, slab: &BoxCollider, base: f32) {
    let mut feet: Vec<_> = prototype
        .colliders
        .iter()
        .filter(|b| {
            let width = b.max[0] - b.min[0];
            let depth = b.max[1] - b.min[1];
            (b.min[2] - base).abs() < TOLERANCE
                && b.max[2] < base + 0.2
                && (width - depth).abs() < TOLERANCE
                && width < 0.7
                && b.min[1] >= slab.min[1] - TOLERANCE
                && b.max[1] <= slab.max[1] + TOLERANCE
        })
        .map(center)
        .collect();
    feet.sort_by(|a, b| a[0].total_cmp(&b[0]));
    assert_eq!(feet.len(), 4, "expected four column plinths under {slab:?}");
    let soffit = slab.min[2];
    for foot in &feet {
        let [x, y, _] = *foot;
        for i in 1..20_u8 {
            let z = base + (soffit - base) * f32::from(i) / 20.;
            assert!(
                prototype.colliders.iter().any(|b| b.contains([x, y, z])),
                "unsupported at {x} {y} {z}"
            );
        }
    }
    for pair in feet.windows(2) {
        let [left, y, _] = pair[0];
        let span = pair[1][0] - left;
        let underside = |fraction: f32| {
            let x = left + fraction * span;
            prototype
                .colliders
                .iter()
                .filter(|b| {
                    (b.max[2] - soffit).abs() < TOLERANCE && b.contains([x, y, soffit - TOLERANCE])
                })
                .map(|b| b.min[2])
                .min_by(f32::total_cmp)
                .expect("arch must meet underside of landing")
        };
        assert!(
            underside(0.5) > underside(0.12) + 0.1,
            "arch must rise towards its crown"
        );
        // A full-height bay has standing room at its crown.
        if soffit - base > 2.4 {
            assert!(underside(0.5) - base > 1.9);
        }
    }
}

#[test]
fn gallery_circuits_and_room_doors_are_walkable_on_every_floor() {
    for mut recipe in [
        BuildingRecipe::palladian(),
        BuildingRecipe::palladian_palace(),
    ] {
        recipe.atlas_size = 128;
        let prototype = generate(&recipe).unwrap();
        let stairs = prototype.layout.staircase.as_ref().unwrap();
        assert_eq!(prototype.layout.room_count, 7 * usize::from(recipe.storeys));
        let west = stairs.bounds.min[0];
        let east = stairs.bounds.max[0];
        let rear = stairs.bounds.max[1];
        let front = (-recipe.depth * 0.5).midpoint(stairs.opening.min[1]);
        for storey in 0..recipe.storeys {
            let floor = recipe.floor_height(storey);
            // Sweep both edges of a two-metre gallery, around both rear corners.
            for distance in [0.30, 1.0, 1.70] {
                let path = [
                    [west - distance, front],
                    [west - distance, rear + distance],
                    [east + distance, rear + distance],
                    [east + distance, front],
                ];
                for segment in path.windows(2) {
                    walk_segment(&prototype, floor, segment[0], segment[1]);
                }
            }
            let wall = recipe.width * 0.5 - recipe.wall_thickness;
            walk_segment(&prototype, floor, [west - 1., front], [east + 1., front]);
            let width = check_gallery_widths(&prototype, floor, stairs);
            assert!((width - 2.).abs() < TOLERANCE);
            for facade in [Facade::West, Facade::East, Facade::North] {
                let along = usize::from(facade != Facade::North);
                let across = 1 - along;
                let normal = facade.normal()[across];
                let rail_edge = match facade {
                    Facade::West => west,
                    Facade::East => east,
                    _ => rear,
                };
                let outer = [wall, recipe.depth * 0.5 - recipe.wall_thickness][across] * normal;
                let prefix = format!(
                    "palladian-room-{storey}-{}-",
                    format!("{facade:?}").to_lowercase()
                );
                let doors: Vec<_> = prototype
                    .doors
                    .iter()
                    .filter(|d| d.id.starts_with(&prefix))
                    .collect();
                assert_eq!(doors.len(), 2);
                for door in doors {
                    assert!(!door.exterior);
                    let closed = door.collider_at(0.);
                    let threshold = [closed.centre[0], closed.centre[1], floor + 0.025];
                    assert!(closed.intersects_capsule(threshold, 0.28, 1.8));
                    let open = door.collider_at(door.swing_angle);
                    assert!(!open.intersects_capsule(threshold, 0.28, 1.8));
                    assert!((open.centre[across] - closed.centre[across]) * normal > 0.45);
                    assert!((threshold[across] - rail_edge) * normal >= 2.);
                    let mut start = [threshold[0], threshold[1]];
                    start[across] = rail_edge + normal;
                    let mut end = start;
                    end[across] = outer - normal * 0.45;
                    walk_segment(&prototype, floor, start, end);
                    if along == 1 && door.id.ends_with("-1") {
                        let x = end[0];
                        walk_segment(
                            &prototype,
                            floor,
                            end,
                            [x, -recipe.depth * 0.5 + recipe.wall_thickness + 0.45],
                        );
                    }
                    let mut wall_probe = threshold;
                    wall_probe[along] += 1.0;
                    assert!(
                        prototype
                            .colliders
                            .iter()
                            .any(|b| b.intersects_capsule(wall_probe, 0.28, 1.8)),
                        "missing wall beside {}",
                        door.id
                    );
                }
            }
        }
    }
}

fn check_gallery_widths(
    prototype: &BuildingPrototype,
    floor: f32,
    stairs: &island_building::StaircaseLayout,
) -> f32 {
    let recipe = &prototype.recipe;
    let south = -recipe.depth * 0.5 + recipe.wall_thickness;
    let height = floor + 1.45;
    let trace = |origin, direction| {
        prototype
            .colliders
            .iter()
            .filter_map(|wall| wall.ray_hit(origin, direction, recipe.width.max(recipe.depth)))
            .min_by(f32::total_cmp)
            .expect("hall wall")
    };
    let front = [0., south + 0.05, height];
    let east = trace(front, [1., 0., 0.]);
    let west = trace(front, [-1., 0., 0.]);
    let gallery = [east - 0.5, stairs.bounds.max[1] + 0.5, height];
    let rear = gallery[1] + trace(gallery, [0., 1., 0.]);
    assert!(
        (east - west).abs() < TOLERANCE,
        "hall must centre on the entrance"
    );
    let east_gallery = east - stairs.bounds.max[0];
    let west_gallery = west + stairs.bounds.min[0];
    let rear_gallery = rear - stairs.bounds.max[1];
    assert!((east_gallery - west_gallery).abs() < TOLERANCE);
    assert!((east_gallery - rear_gallery).abs() < TOLERANCE);
    for i in 0..=12_u8 {
        let y = front[1] + (stairs.opening.min[1] - front[1]) * f32::from(i) / 12.;
        let origin = [0., y, height];
        assert!((trace(origin, [1., 0., 0.]) - east).abs() < TOLERANCE);
        assert!((trace(origin, [-1., 0., 0.]) - west).abs() < TOLERANCE);
    }
    walk_segment(
        prototype,
        floor,
        [0., south + 0.45],
        [0., stairs.opening.min[1] + 0.30],
    );
    for opening in recipe.openings.iter().filter(|o| {
        matches!(o.facade, Facade::South | Facade::North)
            && (recipe.floor_height(o.storey) - floor).abs() < TOLERANCE
    }) {
        // The room-side face is 20 cm past the inner face, with a window casing on the facade.
        let wall_centre = east + 0.10;
        assert!(
            (opening.offset.abs() - wall_centre).abs() >= opening.width * 0.5 + 0.22 - TOLERANCE,
            "partition cuts {}",
            opening.id
        );
    }
    // The projecting lintel is the deepest part of the gallery door casing.
    east_gallery - 0.055
}

#[test]
fn a_fixed_front_window_widens_all_three_galleries_together() {
    let mut recipe = BuildingRecipe::palladian_palace();
    recipe.atlas_size = 128;
    let id = "auto-window-south-5";
    recipe
        .opening_generation
        .as_mut()
        .unwrap()
        .overrides
        .push(island_building::OpeningOverride {
            id: id.into(),
            offset: Some(9.15),
            ..Default::default()
        });
    let prototype = generate(&recipe).unwrap();
    let mut stack = prototype
        .recipe
        .openings
        .iter()
        .filter(|o| o.id.split("-storey-").next() == Some(id));
    assert_eq!(stack.clone().count(), usize::from(recipe.storeys));
    assert!(stack.all(|o| (o.offset - 9.15).abs() < TOLERANCE));
    let stairs = prototype.layout.staircase.as_ref().unwrap();
    for floor in &stairs.floor_heights {
        assert!(check_gallery_widths(&prototype, *floor, stairs) > 2.1);
    }
}

#[test]
fn a_deep_entrance_hall_preserves_the_gallery_width() {
    let mut recipe = BuildingRecipe::palladian();
    recipe.depth = 40.;
    recipe.atlas_size = 128;
    let prototype = generate(&recipe).unwrap();
    let stairs = prototype.layout.staircase.as_ref().unwrap();
    for &floor in &stairs.floor_heights {
        let width = check_gallery_widths(&prototype, floor, stairs);
        assert!((width - 2.).abs() < TOLERANCE);
    }
}

fn walk_segment(prototype: &BuildingPrototype, floor: f32, start: [f32; 2], end: [f32; 2]) {
    for i in 0..=64_u8 {
        let t = f32::from(i) / 64.;
        let feet = [
            start[0] + t * (end[0] - start[0]),
            start[1] + t * (end[1] - start[1]),
            floor + 0.025,
        ];
        assert!(
            prototype
                .colliders
                .iter()
                .all(|b| !b.intersects_capsule(feet, 0.28, 1.8)),
            "blocked at {feet:?}"
        );
        assert!(
            prototype
                .support_colliders
                .iter()
                .any(|b| b.contains([feet[0], feet[1], floor])),
            "missing floor at {feet:?}"
        );
    }
}

#[test]
fn shallow_footprints_report_when_the_rear_gallery_and_rooms_cannot_fit() {
    let mut recipe = BuildingRecipe::palladian();
    recipe.depth = 14.;
    let error = validate(&recipe).unwrap_err();
    assert!(
        error
            .diagnostics
            .iter()
            .any(|d| d.element == "palladian.rooms")
    );
}

#[test]
fn each_room_reaches_one_side_of_a_shared_fireplace_on_every_floor() {
    // This wide window pins the divider near the west door. A centred door
    // would swing into the deeper hearth in this narrow wing.
    let mut compact = openings::resolve(&BuildingRecipe::palladian())
        .unwrap()
        .into_owned();
    compact.width = 20.4;
    compact.opening_generation = None;
    compact
        .openings
        .retain(|o| o.kind == OpeningKind::Door || o.id.starts_with("auto-window-west-1"));
    for window in compact
        .openings
        .iter_mut()
        .filter(|o| o.kind == OpeningKind::Window)
    {
        window.use_default_dimensions = false;
        window.offset = -1.30;
        window.width = 3.96;
    }

    for mut recipe in [
        BuildingRecipe::palladian(),
        BuildingRecipe::palladian_palace(),
        compact,
    ] {
        recipe.atlas_size = 128;
        let building = generate(&recipe).unwrap();
        let stacks = &building.layout.shared_chimneys;
        assert_eq!(stacks.len(), 3);
        let wings = [
            ("west", Facade::West),
            ("east", Facade::East),
            ("north", Facade::North),
        ];
        for ((wing, facade), stack) in wings.into_iter().zip(stacks) {
            assert!(stack.double_sided);
            let [x, y] = stack.centre;
            let [nx, ny, _] = stack.facing.normal();
            let bounds = stack.stack_bounds(&recipe);
            assert!(bounds.max[2] <= building.layout.bounds_max[2]);
            for lod in &building.lods {
                assert_open_stack(lod, &bounds);
            }
            for storey in 0..recipe.storeys {
                let floor = recipe.floor_height(storey);
                let ceiling = [x, y, floor + recipe.wall_height - 0.04];
                assert!(
                    building.colliders.iter().all(|b| !b.contains(ceiling)),
                    "blocked flue on floor {storey}"
                );
                if storey > 0 {
                    assert!(
                        building.support_colliders.iter().all(|b| !b.contains([
                            x,
                            y,
                            floor - 0.05
                        ])),
                        "floor slab crosses flue on floor {storey}"
                    );
                }
                assert!(
                    building
                        .colliders
                        .iter()
                        .any(|b| b.contains([x, y, floor + 0.06]))
                );
                for (bay, sign) in [(1, 1.), (2, -1.)] {
                    let id = format!("palladian-room-{storey}-{wing}-{bay}");
                    let door = building.doors.iter().find(|door| door.id == id).unwrap();
                    let [dx, dy, _] = door.collider_at(0.).centre;
                    let position = [x + sign * nx * 1.35, y + sign * ny * 1.35];
                    // Walk through the doorway before turning towards the dividing wall.
                    let [out_x, out_y, _] = facade.normal();
                    let inside = [dx + out_x * 1.6, dy + out_y * 1.6];
                    walk_segment(&building, floor, [dx, dy], inside);
                    walk_segment(&building, floor, inside, position);
                    let inward = [-sign * nx, -sign * ny, 0.];
                    let distance = |height| {
                        let origin = [position[0], position[1], floor + height];
                        building
                            .colliders
                            .iter()
                            .filter_map(|b| b.ray_hit(origin, inward, 2.7))
                            .min_by(f32::total_cmp)
                            .expect("solid fireplace")
                    };
                    let back = distance(0.7);
                    // Measure the plaster plane above the projecting mantel.
                    let breast = distance(1.6);
                    assert!((back - 1.25).abs() < TOLERANCE, "missing divider in {id}");
                    assert!(
                        (back - breast - 0.55).abs() < TOLERANCE,
                        "wrong firebox depth in {id}"
                    );
                    assert_chimney_breast(&building, stack, floor, sign);
                }
            }
        }
    }
}

fn assert_chimney_breast(
    building: &BuildingPrototype,
    chimney: &island_building::geometry::chimney::SharedChimney,
    floor: f32,
    sign: f32,
) {
    let [x, y] = chimney.centre;
    let [nx, ny, _] = chimney.facing.normal();
    let point = |side: f32, depth: f32, height: f32| {
        [
            x + side * ny + sign * nx * depth,
            y - side * nx + sign * ny * depth,
            floor + height,
        ]
    };
    let mesh = |slot| {
        &building.lods[0]
            .parts
            .iter()
            .find(|p| p.material == slot)
            .unwrap()
            .mesh
    };
    let marble = mesh(MaterialSlot::Marble);
    let plaster = mesh(MaterialSlot::Interior);
    let (wall, front) = if chimney.double_sided {
        (0.10, 0.65)
    } else {
        (-0.365, 0.365)
    };
    let recipe = &building.recipe;
    let ceiling = (floor + recipe.wall_height + recipe.floor_thickness).min(recipe.eaves_height());
    let plaster_height = (recipe.eaves_height() - floor - 0.08).min(recipe.wall_height);
    for side in [-1., 1.] {
        // Only the foot stops at the apron. Above the stone, the cap must
        // turn both corners and meet the outer edge of the marble plinth.
        let edge = side * chimney.width * 0.5;
        let foot = point(edge + side * 0.1, wall + 0.032, 0.);
        let skirting = mesh(MaterialSlot::Trim);
        assert!(has_vertex(skirting, foot), "missing skirting at {foot:?}");
        let jamb = side * (chimney.width * 0.31 + 0.21);
        for (height, projection) in [(0.12, 0.026), (0.162, 0.032), (0.193, 0.)] {
            let outer = edge + side * projection;
            for corner in [
                point(outer, wall + projection, height),
                point(outer, front + projection, height),
                point(jamb, front + projection, height),
            ] {
                assert!(
                    has_vertex(skirting, corner),
                    "missing hearth trim at {corner:?}"
                );
            }
        }
        for depth in [wall, front] {
            let corner = point(edge, depth, plaster_height - 0.18);
            assert!(
                has_vertex(mesh(MaterialSlot::Ceiling), corner),
                "missing scotia at {corner:?}"
            );
        }
        // The jambs and the full-height breast share the room's plaster finish.
        for height in [0.12, ceiling - floor] {
            let corner = point(side * chimney.width * 0.5, front, height);
            for normal in [[sign * nx, sign * ny], [side * ny, -side * nx]] {
                assert!(
                    plaster
                        .positions
                        .iter()
                        .zip(&plaster.normals)
                        .any(|(p, n)| {
                            (0..3).all(|i| (p[i] - corner[i]).abs() < TOLERANCE)
                                && n[0] * normal[0] + n[1] * normal[1] > 0.99
                        }),
                    "missing plaster at {corner:?} facing {normal:?}"
                );
            }
        }
        let edge = side * (chimney.width * 0.5 + 0.20);
        for depth in [wall, front + 0.20] {
            let corner = point(edge, depth, 1.32);
            assert!(
                marble
                    .positions
                    .iter()
                    .any(|p| (0..3).all(|i| (p[i] - corner[i]).abs() < TOLERANCE)),
                "missing mantel corner at {corner:?}"
            );
        }
        let midway = point(edge - side * 0.05, wall.midpoint(front), 1.27);
        assert!(
            building.colliders.iter().any(|b| b.contains(midway)),
            "missing return at {midway:?}"
        );
    }
}

fn assert_open_stack(lod: &BuildingLod, shaft: &BoxCollider) {
    let mesh = |slot| &lod.parts.iter().find(|p| p.material == slot).unwrap().mesh;
    let masonry = mesh(MaterialSlot::Chimney);
    let [shaft_x, shaft_y, _] = center(shaft);
    assert!(
        masonry
            .positions
            .iter()
            .any(|p| (p[2] - shaft.max[2]).abs() < TOLERANCE
                && (p[0] - shaft_x).hypot(p[1] - shaft_y) < 1.)
    );
    // Project roof triangles onto the floor. No pitched face may seal the flue.
    let roof = mesh(MaterialSlot::Roof);
    for tri in roof.indices.chunks_exact(3) {
        if roof.normals[tri[0] as usize][2] < 0.01 {
            continue;
        }
        let [a, b, c] = [tri[0], tri[1], tri[2]].map(|i| roof.positions[i as usize]);
        let outside = |p: [f32; 3], q: [f32; 3]| {
            (q[0] - p[0]) * (shaft_y - p[1]) - (q[1] - p[1]) * (shaft_x - p[0]) < 0.
        };
        assert!(
            outside(a, b) || outside(b, c) || outside(c, a),
            "roof covers stack at {shaft_x}, {shaft_y}"
        );
    }
}

#[test]
fn an_unsplit_wing_has_a_single_fireplace_facing_away_from_the_gallery() {
    let mut recipe = openings::resolve(&BuildingRecipe::palladian())
        .unwrap()
        .into_owned();
    recipe.atlas_size = 128;
    recipe.opening_generation = None;
    // An upstairs picture window spans every possible divider on the west side.
    recipe.openings.retain(|o| {
        o.facade != Facade::West || o.storey == 0 || o.id == "auto-window-west-1-storey-1"
    });
    let window = recipe
        .openings
        .iter_mut()
        .find(|o| o.facade == Facade::West && o.storey == 1)
        .unwrap();
    window.use_default_dimensions = false;
    window.width = 6.;
    window.offset = -1.2;
    let building = generate(&recipe).unwrap();
    let west = building
        .layout
        .shared_chimneys
        .iter()
        .find(|s| !s.double_sided)
        .unwrap();
    assert_eq!(west.facing, Facade::West);
    assert_eq!(building.layout.room_count, 6 * usize::from(recipe.storeys));
    let [x, y] = west.centre;
    for &floor in &building.layout.floor_heights {
        assert_chimney_breast(&building, west, floor, 1.);
        let inside = [x - 1., y, floor + 0.6];
        assert!(
            building
                .colliders
                .iter()
                .all(|b| b.ray_hit(inside, [1., 0., 0.], 1.).is_none())
        );
        assert!(
            building
                .colliders
                .iter()
                .any(|b| b.contains([x + 0.2, y, floor + 0.6]))
        );
    }
}
