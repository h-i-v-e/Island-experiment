//! Paired pews along the nave, facing the chancel.
use super::{
    plan::{Plan, Wall},
    windows,
};
use crate::{MaterialSlot, collision::BoxCollider, geometry::Builder};

const WOOD: MaterialSlot = MaterialSlot::Door;
const PEW_DEPTH: f32 = 0.56;
const PEW_HEIGHT: f32 = 1.02;
const ROW_PITCH: f32 = 1.25;
const MINIMUM_PEW_WIDTH: f32 = 0.95;

pub(super) fn generate(b: &mut Builder, plan: &Plan<'_>, colliders: &mut Vec<BoxCollider>) {
    let door = &plan.r.openings[0];
    let aisle_half = (door.width * 0.75).clamp(1.4, 1.8) * 0.5;
    let inner_wall = plan.n - plan.r.wall_thickness;
    // Allow a side aisle in wider naves and keep the ends inside the pilasters
    // when only a central aisle fits.
    let outside = (inner_wall - 1.05).max((aisle_half + MINIMUM_PEW_WIDTH).min(inner_wall - 0.35));
    let tower_end = -plan.d + plan.c.tower_width;
    let swing_end = -plan.d + plan.r.wall_thickness + door.width * 0.5 + 0.15;
    let south = tower_end.max(swing_end) + 1.05;
    let north = plan.y - plan.t - 1.25;
    let row_span = north - south - PEW_DEPTH;
    if outside - aisle_half < MINIMUM_PEW_WIDTH - 0.001 || row_span < 0. {
        return;
    }
    let gaps = (row_span / ROW_PITCH).floor() as u16;
    let first = south + 0.5 * (row_span - ROW_PITCH * f32::from(gaps));
    for row in 0..=gaps {
        let back = first + f32::from(row) * ROW_PITCH;
        for span in [[-outside, -aisle_half], [aisle_half, outside]] {
            colliders.push(pew(b, span, back));
        }
    }
}

fn pew(b: &mut Builder, [left, right]: [f32; 2], back: f32) -> BoxCollider {
    const END_THICKNESS: f32 = 0.085;
    let front = back + PEW_DEPTH;
    // Join the boards inside the end panels to avoid coplanar outer faces.
    let board_left = left + END_THICKNESS * 0.75;
    let board_right = right - END_THICKNESS * 0.75;
    for (min, max) in [
        (
            [board_left, back + 0.075, 0.41],
            [board_right, front - 0.02, 0.48],
        ),
        (
            [board_left, back + 0.105, 0.35],
            [board_right, front - 0.04, 0.411],
        ),
        (
            [board_left, back + 0.025, 0.475],
            [board_right, back + 0.095, 0.89],
        ),
        (
            [board_left, back + 0.01, 0.875],
            [board_right, back + 0.11, 0.925],
        ),
    ] {
        b.cube(WOOD, min, max);
    }
    for x in [left, right - END_THICKNESS] {
        let side = Wall {
            a: [x, front],
            b: [x, back],
        };
        windows::prism_strip(
            b,
            side,
            &[
                [0., 0., 0.49],
                [0.07, 0., 0.57],
                [0.36, 0., 0.57],
                [0.41, 0., 0.96],
                [0.47, 0., PEW_HEIGHT],
                [0.53, 0., 0.98],
                [PEW_DEPTH, 0., 0.91],
            ],
            [0., END_THICKNESS],
            WOOD,
        );
    }
    if right - left > 2.1 {
        let middle = left.midpoint(right);
        b.cube(
            WOOD,
            [middle - 0.045, back + 0.11, 0.],
            [middle + 0.045, front - 0.06, 0.36],
        );
    }
    BoxCollider {
        min: [left, back, 0.],
        max: [right, front, PEW_HEIGHT],
    }
}
