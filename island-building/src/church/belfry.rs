//! A bronze bell suspended from a timber frame beneath each tower's roof.
use super::plan::{Plan, Rect};
use crate::{MaterialSlot, geometry::Builder};

const METAL: MaterialSlot = MaterialSlot::Hardware;
const WOOD: MaterialSlot = MaterialSlot::Door;
const YOKE_HEIGHT: f32 = 1.64;
const YOKE_DROP_METRES: f32 = 0.5;

// Radius and height in bell radii, from the outer lip up over the crown
// and back down the inside. The final segment closes the hollow lip.
const BELL: [[f32; 2]; 25] = [
    [1.00, 0.00],
    [1.02, 0.045],
    [1.00, 0.11],
    [0.94, 0.165],
    [0.85, 0.28],
    [0.76, 0.45],
    [0.68, 0.69],
    [0.62, 0.92],
    [0.56, 1.13],
    [0.48, 1.31],
    [0.38, 1.44],
    [0.25, 1.51],
    [0.11, 1.54],
    [0.00, 1.54],
    [0.00, 1.42],
    [0.19, 1.42],
    [0.32, 1.37],
    [0.42, 1.27],
    [0.50, 1.10],
    [0.55, 0.89],
    [0.61, 0.66],
    [0.69, 0.43],
    [0.78, 0.25],
    [0.89, 0.00],
    [1.00, 0.00],
];
const CLAPPER: [[f32; 2]; 9] = [
    [0.00, -0.16],
    [0.066, -0.15],
    [0.115, -0.10],
    [0.13, -0.03],
    [0.10, 0.054],
    [0.042, 0.11],
    [0.042, 1.38],
    [0.05, 1.44],
    [0.00, 1.44],
];

pub(super) fn generate(builder: &mut Builder, plan: &Plan<'_>, tower: Rect) {
    let wall = plan.r.wall_thickness;
    let clear_half = (tower.max[0] - tower.min[0]) * 0.5 - wall;
    let soffit = plan.height - 0.12;
    let yoke = soffit - YOKE_DROP_METRES;
    let radius = (clear_half * 0.55).min(plan.window.width * 0.58).min(1.05);
    let mouth = yoke - YOKE_HEIGHT * radius;
    let centre = [
        tower.min[0].midpoint(tower.max[0]),
        tower.min[1].midpoint(tower.max[1]),
    ];
    revolved_metal(builder, centre, mouth, radius, &BELL, 32);
    revolved_metal(builder, centre, mouth, radius, &CLAPPER, 12);
    let stud = 0.1 * radius;
    let [x, y] = centre;
    builder.cube(
        METAL,
        [x - stud, y - stud, mouth + 1.51 * radius],
        [x + stud, y + stud, yoke + 0.022],
    );
    timber_frame(builder, tower, centre, wall, soffit, yoke, radius);
}

fn timber_frame(
    builder: &mut Builder,
    tower: Rect,
    [x, y]: [f32; 2],
    wall: f32,
    soffit: f32,
    yoke: f32,
    radius: f32,
) {
    let half = (radius * 0.12).clamp(0.07, 0.10);
    let offset = radius * 0.83;
    let joist_top = soffit - 0.025;
    let joist_bottom = joist_top - 2. * half;
    let embed = (wall * 0.35).min(0.10);
    let south = tower.min[1] + wall - embed;
    let north = tower.max[1] - wall + embed;
    for centre_x in [x - offset, x + offset] {
        // Two ceiling joists bear on the solid masonry above the window heads.
        builder.cube(
            WOOD,
            [centre_x - half, south, joist_bottom],
            [centre_x + half, north, joist_top],
        );
        // Short blocks join the yoke directly to the ceiling joists.
        builder.cube(
            WOOD,
            [centre_x - half * 0.72, y - half * 0.72, yoke + half],
            [
                centre_x + half * 0.72,
                y + half * 0.72,
                joist_bottom + half * 0.5,
            ],
        );
    }
    let reach = offset + half * 1.30;
    builder.cube(
        WOOD,
        [x - reach, y - half, yoke],
        [x + reach, y + half, yoke + 2. * half],
    );
}

fn revolved_metal(
    builder: &mut Builder,
    [x, y]: [f32; 2],
    mouth: f32,
    radius: f32,
    profile: &[[f32; 2]],
    segments: u16,
) {
    for segment in 0..segments {
        let [a, b] = [segment, segment + 1]
            .map(|i| (std::f32::consts::TAU * f32::from(i) / f32::from(segments)).sin_cos());
        let point = |[r, z]: [f32; 2], (sin, cos): (f32, f32)| {
            [
                x + radius * r * cos,
                y + radius * r * sin,
                mouth + radius * z,
            ]
        };
        for pair in profile.windows(2) {
            let [first, next] = [pair[0], pair[1]];
            let quad = [
                point(first, a),
                point(first, b),
                point(next, b),
                point(next, a),
            ];
            match (first[0] > 0., next[0] > 0.) {
                (true, true) => builder.face(METAL, quad),
                (true, false) => builder.triangle(
                    METAL,
                    [quad[0], quad[1], quad[2]],
                    [[0., 0.], [1., 0.], [0.5, 1.]],
                ),
                (false, true) => builder.triangle(
                    METAL,
                    [quad[0], quad[2], quad[3]],
                    [[0.5, 0.], [1., 1.], [0., 1.]],
                ),
                (false, false) => {}
            }
        }
    }
}
