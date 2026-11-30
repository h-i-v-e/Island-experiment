use island_building::{
    BuildingMesh, BuildingPrototype, BuildingRecipe, MaterialSlot, collision::BoxCollider, generate,
};

const EPSILON: f32 = 0.001;

fn generate_church(mut recipe: BuildingRecipe) -> BuildingPrototype {
    recipe.atlas_size = 128;
    recipe.foundation.stairs = false;
    generate(&recipe).unwrap_or_else(|error| panic!("{}: {error}", recipe.name))
}

fn mesh(prototype: &BuildingPrototype, material: MaterialSlot) -> &BuildingMesh {
    &prototype.lods[0]
        .parts
        .iter()
        .find(|part| part.material == material)
        .unwrap_or_else(|| panic!("missing {material:?} mesh for {}", prototype.recipe.name))
        .mesh
}

fn triangles(mesh: &BuildingMesh) -> impl Iterator<Item = [[f32; 3]; 3]> + '_ {
    mesh.indices
        .chunks_exact(3)
        .map(|ids| [ids[0], ids[1], ids[2]].map(|index| mesh.positions[index as usize]))
}

fn bounds(points: impl IntoIterator<Item = [f32; 3]>) -> Option<BoxCollider> {
    let mut points = points.into_iter();
    let first = points.next()?;
    Some(points.fold(
        BoxCollider {
            min: first,
            max: first,
        },
        |mut bounds, point| {
            for (axis, value) in point.into_iter().enumerate() {
                bounds.min[axis] = bounds.min[axis].min(value);
                bounds.max[axis] = bounds.max[axis].max(value);
            }
            bounds
        },
    ))
}

fn inside_tower(tower: BoxCollider, point: [f32; 3]) -> bool {
    (0..2).all(|axis| (tower.min[axis]..=tower.max[axis]).contains(&point[axis]))
}

fn touches(first: BoxCollider, second: BoxCollider) -> bool {
    (0..3).all(|axis| {
        first.min[axis] <= second.max[axis] + EPSILON
            && second.min[axis] <= first.max[axis] + EPSILON
    })
}

fn short_parish_church() -> BuildingRecipe {
    let mut recipe = BuildingRecipe::parish_church();
    let church = recipe.church.as_mut().unwrap();
    church.tower_width = 2.65;
    church.tower_height = recipe.wall_height + recipe.roof.rise + 1.;
    recipe.opening_defaults.door.width = 1.5;
    recipe.openings[0].width = 1.5;
    recipe.openings[0].swing_degrees = 90.;
    recipe
}

fn assert_belfry_joists(wood: &BuildingMesh, tower: BoxCollider, wall_thickness: f32) {
    let centre = tower.min[0].midpoint(tower.max[0]);
    for side in [-1., 1.] {
        assert!(
            triangles(wood).filter_map(bounds).any(|beam| {
                inside_tower(tower, beam.min)
                    && inside_tower(tower, beam.max)
                    && (beam.min[0] - centre) * side > EPSILON
                    && (beam.max[0] - centre) * side > EPSILON
                    && beam.max[2] >= tower.max[2] - 0.22
                    && beam.max[2] <= tower.max[2] - 0.12 + EPSILON
                    && beam.min[1] > tower.min[1] + EPSILON
                    && beam.min[1] < tower.min[1] + wall_thickness - EPSILON
                    && beam.max[1] < tower.max[1] - EPSILON
                    && beam.max[1] > tower.max[1] - wall_thickness + EPSILON
            }),
            "missing ceiling beam seated in both tower walls on side {side} of {tower:?}"
        );
    }
}

fn assert_pews(church: &BuildingPrototype, wood: &BuildingMesh, expected_pews: usize) {
    let pews: Vec<_> = church
        .colliders
        .iter()
        .filter(|bounds| (bounds.min[2]).abs() < EPSILON && (bounds.max[2] - 1.02).abs() < EPSILON)
        .collect();
    assert_eq!(pews.len(), expected_pews);
    for pew in pews {
        assert!(
            triangles(wood).any(|triangle| triangle.iter().all(|&point| pew.contains(point))),
            "missing pew mesh inside {pew:?}"
        );
    }
}

#[test]
fn each_tower_contains_a_bell_suspended_from_timber() {
    for (recipe, expected_towers, expected_pews) in [
        (BuildingRecipe::gothic_church(), 2, 22),
        (BuildingRecipe::parish_church(), 1, 10),
        (short_parish_church(), 1, 12),
    ] {
        let church = generate_church(recipe);
        let towers = &church.layout.church.as_ref().unwrap().towers;
        let bronze = mesh(&church, MaterialSlot::Hardware);
        let wood = mesh(&church, MaterialSlot::Door);
        assert_eq!(towers.len(), expected_towers);
        assert!(triangles(bronze).all(|triangle| {
            towers
                .iter()
                .any(|tower| triangle.iter().all(|point| inside_tower(*tower, *point)))
        }));

        for &tower in towers {
            let points = bronze
                .positions
                .iter()
                .copied()
                .filter(|&point| inside_tower(tower, point));
            let bell = bounds(points.clone()).expect("every tower has bronze geometry");
            let centre = [0, 1].map(|axis| tower.min[axis].midpoint(tower.max[axis]));
            let clear_radius = (tower.max[0] - tower.min[0]) * 0.5 - church.recipe.wall_thickness;
            assert!(
                points.clone().all(|[x, y, z]| {
                    (x - centre[0]).hypot(y - centre[1]) < clear_radius
                        && z > church.recipe.wall_height
                        && z <= tower.max[2] - 0.12 + EPSILON
                }),
                "bell outside the upper chamber: {bell:?} in {tower:?}"
            );
            assert!(bell.max[2] - bell.min[2] > 0.3);
            for (axis, coordinate) in centre.into_iter().enumerate() {
                assert!((bell.min[axis].midpoint(bell.max[axis]) - coordinate).abs() < 0.05);
                assert!(bell.max[axis] - bell.min[axis] > 0.3);
            }

            let crown = bounds(
                triangles(bronze)
                    .filter(|triangle| {
                        triangle.iter().all(|&point| inside_tower(tower, point))
                            && triangle
                                .iter()
                                .any(|point| point[2] >= bell.max[2] - EPSILON)
                    })
                    .flatten(),
            )
            .unwrap();
            let yoke_bottom = tower.max[2] - 0.12 - 0.5;
            assert!(
                triangles(wood).filter_map(bounds).any(|timber| {
                    (timber.min[2] - yoke_bottom).abs() < EPSILON && touches(timber, crown)
                }),
                "bell crown must reach the yoke half a metre below the ceiling: {crown:?}"
            );
            assert!(
                wood.positions
                    .iter()
                    .any(|&point| { inside_tower(tower, point) && point[2] > bell.max[2] }),
                "no timber above the bell in {tower:?}"
            );
            assert_belfry_joists(wood, tower, church.recipe.wall_thickness);
            assert!(
                church
                    .colliders
                    .iter()
                    .all(|&collider| !touches(collider, bell)),
                "bell introduced a collision box in the open belfry"
            );
        }

        assert_pews(&church, wood, expected_pews);
        assert!(church.lods[1..].iter().all(|lod| {
            lod.parts.iter().all(|part| match part.material {
                MaterialSlot::Hardware => false,
                MaterialSlot::Door => part
                    .mesh
                    .positions
                    .iter()
                    .all(|point| point[2] < church.recipe.wall_height),
                _ => true,
            })
        }));
    }
}
