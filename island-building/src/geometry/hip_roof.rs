//! Four equal-pitch roof faces meet at a ridge, or at one apex on a square plan.
use super::Builder;
use crate::{BuildingRecipe, Facade, MaterialSlot, collision::BoxCollider};

pub(crate) fn run(recipe: &BuildingRecipe) -> f32 {
    recipe.width.min(recipe.depth) * 0.5
}

fn profile(recipe: &BuildingRecipe) -> (f32, f32) {
    match recipe.palladian {
        Some(style) => (
            crate::palladian::cornice_height(recipe),
            style.pediment_rise,
        ),
        None => (recipe.eaves_height(), recipe.roof.rise),
    }
}

/// Upper roof surface elevation across the footprint and overhanging eaves.
pub(crate) fn height_at(recipe: &BuildingRecipe, x: f32, y: f32) -> f32 {
    let inset = (recipe.width * 0.5 - x.abs()).min(recipe.depth * 0.5 - y.abs());
    let (eaves, rise) = profile(recipe);
    eaves + recipe.roof.effective_thickness() + rise * (inset / run(recipe))
}

/// Clip each pitch separately so shafts can straddle a hip or the ridge.
fn pierced_pitch(
    builder: &mut Builder,
    top: &[[f32; 3]],
    shafts: &[BoxCollider],
    surface: impl Fn([f32; 2]) -> ([f32; 3], [f32; 2]),
) {
    let mut pieces = vec![top.iter().map(|p| [p[0], p[1]]).collect::<Vec<_>>()];
    for shaft in shafts {
        let [x0, y0, _] = shaft.min;
        let [x1, y1, _] = shaft.max;
        let cut = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
        pieces = pieces
            .into_iter()
            .flat_map(|polygon| super::timber_frame::subtract(polygon, &cut))
            .collect();
    }
    for polygon in pieces {
        for pair in polygon[1..].windows(2) {
            let triangle = [polygon[0], pair[0], pair[1]].map(&surface);
            builder.triangle(
                MaterialSlot::Roof,
                triangle.map(|p| p.0),
                triangle.map(|p| p.1),
            );
        }
    }
}

pub(crate) fn generate(builder: &mut Builder, recipe: &BuildingRecipe, shafts: &[BoxCollider]) {
    let run = run(recipe);
    let (eaves, rise) = profile(recipe);
    let projection = recipe.roof.overhang;
    let pitch = rise / run;
    // The roof underside meets the cornice at the wall line.
    let outer_height = eaves - projection * pitch;
    let thickness = recipe.roof.effective_thickness();

    for facade in Facade::ALL {
        let half = facade.length(recipe) * 0.5;
        let edge = |inset: f32, height: f32| {
            let end = half - inset;
            [-end, end].map(|along| facade.point(recipe, along, height, inset))
        };
        let [left, right] = edge(-projection, outer_height);
        let [ridge_left, ridge_right] = edge(run, eaves + rise);
        let roof_surface = |[x, y, z]: [f32; 3]| [x, y, z + thickness];
        let top = [left, right, ridge_right, ridge_left].map(roof_surface);

        // The material transform expects half a texture unit per metre. U runs
        // up the slope through slate courses, and V runs along the eave.
        let tangent = facade.tangent();
        let uv = |[x, y, _]: [f32; 3], inset: f32| {
            [
                (inset + projection) * pitch.hypot(1.) * 0.5,
                (x * tangent[0] + y * tangent[1] + half + projection) * 0.5,
            ]
        };
        let top_uv = [
            uv(left, -projection),
            uv(right, -projection),
            uv(ridge_right, run),
            uv(ridge_left, run),
        ];
        if !shafts.is_empty() {
            let count = if half > run { 4 } else { 3 };
            let normal = facade.normal();
            let edge = facade.point(recipe, 0., 0., 0.);
            pierced_pitch(builder, &top[..count], shafts, |[x, y]| {
                let inset = (edge[0] - x) * normal[0] + (edge[1] - y) * normal[1];
                let point = [x, y, eaves + inset * pitch + thickness];
                (point, uv(point, inset))
            });
        } else if half > run {
            builder.quad(MaterialSlot::Roof, top, top_uv);
        } else {
            builder.triangle(
                MaterialSlot::Roof,
                [top[0], top[1], top[2]],
                [top_uv[0], top_uv[1], top_uv[2]],
            );
        }

        let [left_uv, right_uv] = [top_uv[0], top_uv[1]];
        builder.quad(
            MaterialSlot::Roof,
            [left, right, top[1], top[0]],
            [
                [-thickness * 0.5, left_uv[1]],
                [-thickness * 0.5, right_uv[1]],
                right_uv,
                left_uv,
            ],
        );

        if projection > 0. {
            let [wall_left, wall_right] = edge(0., eaves);
            builder.quad(
                MaterialSlot::Roof,
                [right, left, wall_left, wall_right],
                [right_uv, left_uv, uv(wall_left, 0.), uv(wall_right, 0.)],
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hip_closes_at_the_eaves_and_ridge_with_outward_faces() {
        for (width, depth, projection, upwards, downwards) in [
            (24., 14., 0.35, 6, 8),
            (14., 24., 0.35, 6, 8),
            (14., 14., 0., 4, 0),
        ] {
            let mut recipe = BuildingRecipe::hut();
            recipe.width = width;
            recipe.depth = depth;
            recipe.roof.overhang = projection;
            let mut builder = Builder::default();
            generate(&mut builder, &recipe, &[]);
            let lod = builder.finish();
            let mesh = &lod.parts[0].mesh;

            let mut facing_up = 0;
            let mut facing_down = 0;
            let mut fascia = 0;
            for triangle in mesh.indices.chunks_exact(3) {
                let normal = mesh.normals[triangle[0] as usize];
                assert!(normal.iter().all(|component| component.is_finite()));
                for &index in triangle {
                    let [x, y, z] = mesh.positions[index as usize];
                    let top = height_at(&recipe, x, y);
                    let bottom = top - recipe.roof.effective_thickness();
                    if normal[2] > 0.01 {
                        assert!((z - top).abs() < 0.0001);
                    } else if normal[2] < -0.01 {
                        assert!((z - bottom).abs() < 0.0001);
                    } else {
                        assert!(x * normal[0] + y * normal[1] > 0.);
                    }
                }
                if normal[2] > 0.01 {
                    facing_up += 1;
                } else if normal[2] < -0.01 {
                    facing_down += 1;
                } else {
                    fascia += 1;
                }
            }
            assert_eq!([facing_up, facing_down, fascia], [upwards, downwards, 8]);
        }
    }
}
