//! Four equal-pitch roof faces meet at a ridge, or at one apex on a square plan.
use super::{Builder, roof_covering};
use crate::{BuildingRecipe, Facade, MaterialSlot, collision::BoxCollider};

mod slate;
pub(crate) use slate::courses;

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

#[derive(Clone, Copy)]
pub(crate) enum Pitch {
    Hip,
    Wings([Eave; 2]),
    Canopy,
}

impl Pitch {
    fn main(recipe: &BuildingRecipe, facade: Facade) -> Self {
        if facade == Facade::South
            && recipe.roof.has_timber_edges()
            && let Some(style) = recipe.palladian
        {
            let half = recipe.width * 0.5 * style.portico_width_ratio;
            Self::Wings([-half, half].map(|side| Eave::valley(recipe, side)))
        } else {
            Self::Hip
        }
    }
}

/// Clip each pitch separately so shafts can straddle a hip or the ridge.
fn exposed(top: &[[f32; 3]; 4], shafts: &[BoxCollider], pitch: Pitch) -> Vec<Vec<[f32; 2]>> {
    let xy = |p: [f32; 3]| [p[0], p[1]];
    // Stop the front courses at the valleys. Even a thin raised lip would
    // otherwise break through the canopy on the opposite side of the join.
    let [a, b, c, d] = top.map(xy);
    let apex = (c[0] - d[0]).hypot(c[1] - d[1]) < 0.0001;
    let mut pieces = match pitch {
        Pitch::Wings([left, right]) => {
            let peak = [0., c[1]];
            if apex {
                vec![vec![a, xy(left.tile), peak], vec![xy(right.tile), b, peak]]
            } else {
                vec![
                    vec![a, xy(left.tile), peak, d],
                    vec![xy(right.tile), b, c, peak],
                ]
            }
        }
        _ if apex => vec![vec![a, b, c]],
        _ => vec![vec![a, b, c, d]],
    };
    for shaft in shafts {
        let [x0, y0, _] = shaft.min;
        let [x1, y1, _] = shaft.max;
        let cut = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
        pieces = pieces
            .into_iter()
            .flat_map(|polygon| super::timber_frame::subtract(polygon, &cut))
            .collect();
    }
    pieces
}

fn pierced_pitch(
    builder: &mut Builder,
    pieces: Vec<Vec<[f32; 2]>>,
    surface: impl Fn([f32; 2]) -> ([f32; 3], [f32; 2]),
) {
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

pub(crate) fn generate(
    builder: &mut Builder,
    recipe: &BuildingRecipe,
    shafts: &[BoxCollider],
    course: Option<f32>,
) {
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
        let face = Pitch::main(recipe, facade);
        if let Some(spacing) = course {
            courses(builder, recipe, top, shafts, spacing, face);
        } else if !shafts.is_empty() || matches!(face, Pitch::Wings(_)) {
            let normal = facade.normal();
            let edge = facade.point(recipe, 0., 0., 0.);
            pierced_pitch(builder, exposed(&top, shafts, face), |[x, y]| {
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
        if recipe.roof.has_timber_edges() {
            timber_eaves(builder, recipe, facade, face);
            continue;
        }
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

/// One end of an eave, measured at the slate surface, fascia foot and wall.
/// Sharing these three points also mitres the drip and soffit at inside corners.
#[derive(Clone, Copy)]
pub(crate) struct Eave {
    pub tile: [f32; 3],
    pub board: [f32; 3],
    pub wall: [f32; 3],
}

impl Eave {
    fn new(recipe: &BuildingRecipe, point: impl Fn(f32) -> [f32; 3]) -> Self {
        let projection = recipe.roof.overhang;
        let mut tile = point(projection);
        tile[2] += recipe.roof.effective_thickness();
        Self {
            tile,
            board: point((projection - roof_covering::DRIP).max(0.)),
            wall: point(0.),
        }
    }

    /// Follow the valley out past the wall. The two pitches have the same
    /// rise, so their horizontal offsets scale with their respective runs.
    pub(crate) fn valley(recipe: &BuildingRecipe, side: f32) -> Self {
        let (eaves, rise) = profile(recipe);
        Self::new(recipe, |outset| {
            let fraction = outset / run(recipe);
            [
                side * (1. + fraction),
                -recipe.depth * 0.5 - outset,
                eaves - rise * fraction,
            ]
        })
    }
}

fn timber_eaves(builder: &mut Builder, recipe: &BuildingRecipe, facade: Facade, face: Pitch) {
    let half = facade.length(recipe) * 0.5;
    let (eaves, rise) = profile(recipe);
    let corner = |sign: f32| {
        Eave::new(recipe, |outset| {
            let z = eaves - outset * rise / run(recipe);
            facade.point(recipe, sign * (half + outset), z, -outset)
        })
    };
    if let Pitch::Wings([left, right]) = face {
        timber_eave(builder, recipe, [corner(-1.), left]);
        timber_eave(builder, recipe, [right, corner(1.)]);
    } else {
        timber_eave(builder, recipe, [corner(-1.), corner(1.)]);
    }
}

pub(crate) fn timber_eave(builder: &mut Builder, recipe: &BuildingRecipe, ends: [Eave; 2]) {
    let [left, right] = ends.map(|end| end.board);
    let [start, end] = ends.map(|end| end.tile);
    let [a, b] = [start, end].map(|[x, y, z]| [x, y, z - roof_covering::SLATE]);
    let length = super::distance(a, b) * 0.5;
    let lip = roof_covering::SLATE * 0.5;
    builder.quad(
        MaterialSlot::Roof,
        [a, b, end, start],
        [[-lip, 0.], [-lip, length], [0., length], [0., 0.]],
    );
    let height = recipe.roof.thickness - roof_covering::SLATE;
    roof_covering::fascia(builder, [left, right], height);
    if a[..2] != left[..2] || b[..2] != right[..2] {
        let raise = |[x, y, z]: [f32; 3]| [x, y, z + height];
        builder.face(MaterialSlot::Roof, [b, a, raise(left), raise(right)]);
    }
    let [wall_left, wall_right] = ends.map(|end| end.wall);
    if left[..2] != wall_left[..2] || right[..2] != wall_right[..2] {
        builder.face(MaterialSlot::Fascia, [right, left, wall_left, wall_right]);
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
            generate(&mut builder, &recipe, &[], None);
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
