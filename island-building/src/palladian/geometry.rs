use super::Portico;
use crate::{
    BuildingRecipe, MaterialSlot, OpeningKind,
    collision::BoxCollider,
    geometry::{Builder, hip_roof, roof_covering, slabs},
};
use std::f32::consts::TAU;

pub(super) fn append(
    builder: &mut Builder,
    recipe: &BuildingRecipe,
    portico: Portico,
    lod: usize,
    shafts: &[BoxCollider],
    course: Option<f32>,
) {
    let sides = match lod {
        0 => 24,
        1 => 12,
        _ => 8,
    };
    for centre in portico.column_centres() {
        column(
            builder,
            MaterialSlot::Trim,
            centre,
            [portico.base_z, portico.entablature_z],
            portico.radius,
            sides,
        );
    }
    entablature(builder, recipe, portico, lod);
    hip_roof::generate(builder, recipe, shafts, course);
    pediment(builder, recipe, portico, course);
    body_mouldings(builder, recipe);
    if lod < 2 {
        window_hoods(builder, recipe);
    }
}

pub(super) fn column(
    builder: &mut Builder,
    material: MaterialSlot,
    centre: [f32; 2],
    [base, top]: [f32; 2],
    radius: f32,
    sides: u16,
) {
    let course = radius.min((top - base) * 0.18);
    square_course(
        builder,
        material,
        centre,
        radius * 1.38,
        [base, base + 0.30 * course],
    );
    let profile = [
        [base + 0.30 * course, 1.21],
        [base + 0.42 * course, 1.28],
        [base + 0.56 * course, 1.18],
        [base + 0.68 * course, 1.00],
        [
            base + 0.68 * course + 0.35 * (top - base - 1.50 * course),
            0.99,
        ],
        [top - 0.82 * course, 0.78],
        [top - 0.72 * course, 0.90],
        [top - 0.62 * course, 0.90],
        [top - 0.50 * course, 0.80],
        [top - 0.41 * course, 0.87],
        [top - 0.25 * course, 1.22],
    ];
    if sides == 8 {
        let silhouette = [0, 2, 3, 5, 9, 10].map(|i| profile[i]);
        revolved_profile(builder, material, centre, radius, sides, &silhouette);
    } else {
        revolved_profile(builder, material, centre, radius, sides, &profile);
    }
    square_course(
        builder,
        material,
        centre,
        radius * 1.42,
        [top - 0.25 * course, top],
    );
}

fn square_course(
    builder: &mut Builder,
    material: MaterialSlot,
    [x, y]: [f32; 2],
    half: f32,
    [low, high]: [f32; 2],
) {
    builder.cube(
        material,
        [x - half, y - half, low],
        [x + half, y + half, high],
    );
}

pub(super) fn revolved_profile(
    builder: &mut Builder,
    material: MaterialSlot,
    centre: [f32; 2],
    radius: f32,
    sides: u16,
    profile: &[[f32; 2]],
) {
    let angle = TAU / f32::from(sides);
    let point = |i: u16, [z, scale]: [f32; 2]| {
        let (sin, cos) = (angle * f32::from(i % sides)).sin_cos();
        [
            centre[0] + cos * radius * scale,
            centre[1] + sin * radius * scale,
            z,
        ]
    };
    let width = angle * radius * 0.5;
    for pair in profile.windows(2) {
        let [low, high] = [pair[0], pair[1]];
        for side in 0..sides {
            let next = side + 1;
            let [u0, u1] = [f32::from(side) * width, f32::from(next) * width];
            builder.quad(
                material,
                [
                    point(side, low),
                    point(next, low),
                    point(next, high),
                    point(side, high),
                ],
                [
                    [u0, low[0] * 0.5],
                    [u1, low[0] * 0.5],
                    [u1, high[0] * 0.5],
                    [u0, high[0] * 0.5],
                ],
            );
        }
    }
}

fn entablature(builder: &mut Builder, recipe: &BuildingRecipe, portico: Portico, lod: usize) {
    let front = portico.wall_y - portico.depth;
    let height = portico.pediment_base_z - portico.entablature_z;
    for (low, high, outset, slot) in [
        (0., 0.26, -0.04, MaterialSlot::Trim),
        (0.26, 0.36, 0.01, MaterialSlot::Trim),
        (0.36, 0.80, -0.08, MaterialSlot::Wall),
        (0.80, 0.91, 0.04, MaterialSlot::Trim),
        (0.91, 1., 0.15, MaterialSlot::Trim),
    ] {
        let z = |fraction| portico.entablature_z + fraction * height;
        // The recessed frieze is flush with the main walls. Join each course
        // across the two returns without a seam or a band behind the pediment.
        let margin = outset + 0.08;
        let x = recipe.width * 0.5 + margin;
        let y = recipe.depth * 0.5 + margin;
        let wing = BoxCollider {
            min: [-x, -y, z(low)],
            max: [x, y, z(high)],
        };
        let porch = BoxCollider {
            min: [-portico.half_width - outset, front - outset, z(low)],
            max: [portico.half_width + outset, -y, z(high)],
        };
        slabs::joined_boxes(builder, slot, &[wing, porch]);
    }
    if lod == 0 {
        dentils(builder, recipe, portico, height);
    }
}

fn dentils(builder: &mut Builder, recipe: &BuildingRecipe, portico: Portico, height: f32) {
    let x = recipe.width * 0.5;
    let y = recipe.depth * 0.5;
    let side = portico.half_width - 0.08;
    let front = -y - portico.depth + 0.08;
    let outline = [
        [-x, -y],
        [-side, -y],
        [-side, front],
        [side, front],
        [side, -y],
        [x, -y],
        [x, y],
        [-x, y],
        [-x, -y],
    ];
    let top = portico.entablature_z + height * 0.80;
    let pitch = (2. * side / 22.).clamp(0.35, 0.85);
    for edge in outline.windows(2) {
        dentil_row(builder, edge[0], edge[1], pitch, [top - height * 0.15, top]);
    }
}

fn dentil_row(
    builder: &mut Builder,
    start: [f32; 2],
    end: [f32; 2],
    pitch: f32,
    [low, high]: [f32; 2],
) {
    let [x, y] = [end[0] - start[0], end[1] - start[1]];
    let length = x.hypot(y);
    // Each side is at most 40 m long, with a minimum 35 cm pitch.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let count = (length / pitch).round().max(1.) as u16;
    let half = (length / f32::from(count) * 0.26).min(0.09);
    let [dx, dy] = if x == 0. {
        [0.085, half]
    } else {
        [half, 0.085]
    };
    for i in 0..count {
        let t = (f32::from(i) + 0.5) / f32::from(count);
        let cx = start[0] + t * x + y / length * 0.075;
        let cy = start[1] + t * y - x / length * 0.075;
        builder.cube(
            MaterialSlot::Trim,
            [cx - dx, cy - dy, low],
            [cx + dx, cy + dy, high],
        );
    }
}

fn pediment(builder: &mut Builder, recipe: &BuildingRecipe, portico: Portico, course: Option<f32>) {
    let front = portico.wall_y - portico.depth;
    let [left, ridge, right] = [
        [-portico.half_width, portico.pediment_base_z],
        [0., portico.pediment_top_z],
        [portico.half_width, portico.pediment_base_z],
    ];
    let profile = [left, right, ridge];
    builder.triangle(
        MaterialSlot::Wall,
        profile.map(|[x, z]| [x, front + 0.02, z]),
        profile.map(|[x, z]| [x * 0.5, z * 0.5]),
    );

    for edge in [[left, ridge], [ridge, right]] {
        let timber = recipe.roof.has_timber_edges();
        raking_cornice(builder, edge, front, if timber { 0. } else { 0.03 });
        if timber {
            canopy_slope(builder, recipe, edge, front, course);
        } else {
            plain_canopy(builder, recipe, edge, front, portico.wall_y);
        }
    }
}

fn raking_cornice(builder: &mut Builder, edge: [[f32; 2]; 2], front: f32, top: f32) {
    let at = |[x, z]: [f32; 2], outset, offset| [x, front - outset, z + offset];
    let [left, right] = edge;
    let band = |outset, bottom, top| {
        [
            at(left, outset, bottom),
            at(right, outset, bottom),
            at(right, outset, top),
            at(left, outset, top),
        ]
    };
    builder.face(MaterialSlot::Trim, band(0.07, -0.20, -0.08));
    builder.face(MaterialSlot::Trim, band(0.13, -0.08, top));
    for (height, near, far) in [(-0.20, 0.07, -0.02), (-0.08, 0.13, 0.07)] {
        builder.face(
            MaterialSlot::Trim,
            [
                at(left, far, height),
                at(right, far, height),
                at(right, near, height),
                at(left, near, height),
            ],
        );
    }
    let left_side = left[0] < 0.;
    let eave = if left_side { left } else { right };
    for (outset, low, high) in [(0.07, -0.20, -0.08), (0.13, -0.08, top)] {
        let mut cap = [
            at(eave, -0.02, low),
            at(eave, outset, low),
            at(eave, outset, high),
            at(eave, -0.02, high),
        ];
        if !left_side {
            cap.reverse();
        }
        builder.face(MaterialSlot::Trim, cap);
    }
}

fn canopy_slope(
    builder: &mut Builder,
    recipe: &BuildingRecipe,
    [left, right]: [[f32; 2]; 2],
    front: f32,
    course: Option<f32>,
) {
    let left_side = left[0] < 0.;
    let (side, peak) = if left_side {
        (left, right)
    } else {
        (right, left)
    };
    let valley = hip_roof::Eave::valley(recipe, side[0]);
    let ridge_y = -recipe.depth * 0.5 + hip_roof::run(recipe);
    let ridge = [0., ridge_y, peak[1] + recipe.roof.thickness];

    // Carry the same profile around the front rake and back to the valley.
    let board_y = front - 0.16;
    let at_front = |mut end: hip_roof::Eave| {
        end.tile[1] = board_y - roof_covering::DRIP;
        end.board[1] = board_y;
        end.wall[1] = front + 0.02;
        end
    };
    let corner = at_front(valley);
    let apex = at_front(hip_roof::Eave {
        tile: ridge,
        board: [0., ridge_y, peak[1]],
        wall: [0., ridge_y, peak[1]],
    });
    let (rake, eave, slope) = if left_side {
        (
            [corner, apex],
            [valley, corner],
            [corner.tile, apex.tile, ridge, valley.tile],
        )
    } else {
        (
            [apex, corner],
            [corner, valley],
            [apex.tile, corner.tile, valley.tile, ridge],
        )
    };
    canopy_tiles(builder, recipe, slope, left_side, course);
    hip_roof::timber_eave(builder, recipe, rake);
    hip_roof::timber_eave(builder, recipe, eave);
}

fn plain_canopy(
    builder: &mut Builder,
    recipe: &BuildingRecipe,
    [left, right]: [[f32; 2]; 2],
    front: f32,
    wall_y: f32,
) {
    let start = front - 0.13;
    let roof = |[x, z]: [f32; 2], y| [x, y, z + recipe.roof.effective_thickness()];
    let ridge_y = wall_y + hip_roof::run(recipe);
    let back = |p: [f32; 2]| roof(p, if p[0] == 0. { ridge_y } else { wall_y });
    let slope = [
        roof(left, start),
        roof(right, start),
        back(right),
        back(left),
    ];
    let left_side = left[0] < 0.;
    canopy_tiles(builder, recipe, slope, left_side, None);
    let foot = |[x, z]: [f32; 2]| [x, start, z + 0.03];
    builder.face(
        MaterialSlot::Trim,
        [foot(left), foot(right), slope[1], slope[0]],
    );
    let eave = if left_side { left } else { right };
    let [x, z] = eave;
    let cap_end = front + 0.02;
    for (a, b, lower) in [(start, cap_end, z + 0.03), (cap_end, wall_y, z)] {
        let [a, b] = if left_side { [b, a] } else { [a, b] };
        builder.face(
            MaterialSlot::Trim,
            [[x, a, lower], [x, b, lower], roof(eave, b), roof(eave, a)],
        );
    }
}

fn canopy_tiles(
    builder: &mut Builder,
    recipe: &BuildingRecipe,
    slope: [[f32; 3]; 4],
    left_side: bool,
    course: Option<f32>,
) {
    let [left, right, _, _] = slope;
    let start = left[1];
    let eave = if left_side { left } else { right };
    let scale = (right[2] - left[2]).hypot(right[0] - left[0]) / (right[0] - left[0]);
    let uv = |[x, y, _]: [f32; 3]| {
        let u = if recipe.roof.has_timber_edges() {
            (x - eave[0]).abs()
        } else {
            x - left[0]
        };
        [u * scale * 0.5, (y - start) * 0.5]
    };
    if let Some(spacing) = course {
        // Leave a narrow continuous flashing at the valley, where the two
        // different pitches meet. Both edges still land on the hip plane.
        let [a, b, c, d] = slope;
        let [inner_c, inner_d] = [c, d].map(|[x, y, z]| [x, y - 0.05, z]);
        let flashing = [inner_d, inner_c, c, d];
        builder.quad(MaterialSlot::Roof, flashing, flashing.map(uv));
        let panel = if left_side {
            [inner_d, a, b, inner_c]
        } else {
            [b, inner_c, inner_d, a]
        };
        hip_roof::courses(
            builder,
            recipe,
            panel,
            &[],
            spacing,
            hip_roof::Pitch::Canopy,
        );
    } else {
        builder.quad(MaterialSlot::Roof, slope, slope.map(uv));
    }
}

fn body_mouldings(builder: &mut Builder, recipe: &BuildingRecipe) {
    let half = [recipe.width * 0.5, recipe.depth * 0.5];
    for storey in 1..recipe.storeys {
        let height = recipe.floor_height(storey);
        perimeter(
            builder,
            half,
            height,
            &[
                [-0.12, 0.],
                [-0.12, 0.09],
                [-0.07, 0.13],
                [0., 0.13],
                [0., 0.],
            ],
        );
    }
}

fn perimeter(builder: &mut Builder, half: [f32; 2], datum: f32, profile: &[[f32; 2]]) {
    let ring = |[z, outset]: [f32; 2]| {
        let [x, y] = half.map(|width| width + outset);
        let z = z + datum;
        [[-x, -y, z], [x, -y, z], [x, y, z], [-x, y, z]]
    };
    for pair in profile.windows(2) {
        let [lower, upper] = [ring(pair[0]), ring(pair[1])];
        for side in 0..4 {
            let next = (side + 1) % 4;
            builder.face(
                MaterialSlot::Trim,
                [lower[side], lower[next], upper[next], upper[side]],
            );
        }
    }
}

fn window_hoods(builder: &mut Builder, recipe: &BuildingRecipe) {
    for window in recipe
        .openings
        .iter()
        .filter(|opening| opening.kind == OpeningKind::Window && opening.storey == 1)
    {
        let base = recipe.floor_height(window.storey) + window.sill + window.height + 0.075;
        if base + 0.12 >= recipe.floor_height(window.storey) + recipe.wall_height - 0.12 {
            continue;
        }
        let half = window.width * 0.5 + 0.055;
        let a = window.facade.point(recipe, window.offset - half, base, 0.);
        let b = window
            .facade
            .point(recipe, window.offset + half, base + 0.12, -0.16);
        builder.cube(
            MaterialSlot::Trim,
            std::array::from_fn(|i| a[i].min(b[i])),
            std::array::from_fn(|i| a[i].max(b[i])),
        );
    }
}
