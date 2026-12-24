//! The same marble surround and iron grate fit wall and back-to-back fireplaces.
use super::{Builder, Frame};
use crate::{
    ChimneyRecipe, MaterialSlot,
    collision::BoxCollider,
    geometry::{slabs, timber_frame::junction::CASING_MARGIN},
};

pub(super) const JAMB_WIDTH: f32 = 0.21;
pub(super) const PLINTH_DEPTH: f32 = 0.08;
pub(super) const PLINTH_HEIGHT: f32 = 0.16;

// The rolled top of the skirting starts just above the hearth stone.
pub(crate) const SKIRTING_HEIGHT: f32 = 0.193;
pub(crate) const SKIRTING_CAP: &[[f32; 2]] = &[
    [0.026, ChimneyRecipe::STANDARD.hearth_height],
    [0.026, 0.147],
    [0.032, 0.153],
    [0.032, 0.162],
    [0.026, 0.167],
    [0.020, 0.170],
    [0.016, 0.176],
    [0.015, 0.188],
    [0.011, SKIRTING_HEIGHT],
    [0., SKIRTING_HEIGHT],
];

/// Raised jambs, header and projecting shelf on one side of a fireplace.
pub(super) fn surround(b: &mut Builder, f: &Frame<'_>, colliders: &mut Vec<BoxCollider>) {
    let c = f.chimney;
    let opening = c.firebox_width * 0.5;
    let border = ((c.width - c.firebox_width) * 0.5).min(0.18);
    let back = f.front() - 0.005;
    let front = f.front() + 0.045;
    let header = f.opening_top() + 0.14;
    for (min, max) in [
        (
            [-opening - border, back, c.hearth_height],
            [-opening, front, f.opening_top()],
        ),
        (
            [opening, back, c.hearth_height],
            [opening + border, front, f.opening_top()],
        ),
        (
            [-opening - border, back, f.opening_top()],
            [opening + border, front, header],
        ),
    ] {
        f.solid(b, MaterialSlot::Marble, colliders, min, max);
    }
    mantel(b, f, colliders, header);
    // The Palladian room outline already sweeps this profile continuously.
    if f.shared.is_none() {
        hearth_trim(b, f);
    }
}

fn hearth_trim(b: &mut Builder, f: &Frame<'_>) {
    let c = f.chimney;
    let breast = c.width * 0.5;
    let plinth = c.firebox_width * 0.5 + JAMB_WIDTH;
    for sign in [-1., 1.] {
        let course = |[depth, height]: [f32; 2]| {
            let z = c.hearth_height + (height - SKIRTING_CAP[0][1]);
            let side = sign * (breast + depth);
            let front = if plinth < breast {
                f.front() + depth
            } else {
                f.front()
            };
            [
                [side, f.back(), z],
                [side, front, z],
                [sign * plinth, front, z],
            ]
        };
        for &[start, end] in SKIRTING_CAP.array_windows() {
            let lower = course(start);
            let upper = course(end);
            // Narrow custom jambs can leave no exposed plaster across the front.
            let sides = if plinth < breast { 2 } else { 1 };
            for i in 0..sides {
                let mut face = [lower[i], lower[i + 1], upper[i + 1], upper[i]];
                if sign < 0. {
                    face.reverse();
                }
                f.face(b, MaterialSlot::Trim, face);
            }
        }
    }
}

// Keep the shelf inside a shallow hearth and clear of nearby window and door
// casings on saved layouts. Scale all three courses to preserve the profile.
fn mantel_projection(f: &Frame<'_>) -> f32 {
    let c = f.chimney;
    if f.shared.is_some() {
        return ChimneyRecipe::MANTEL_OVERHANG;
    }
    f.recipe
        .openings
        .iter()
        .filter(|o| o.storey == f.storey && o.facade == c.facade)
        .map(|o| (o.offset - c.offset).abs() - (o.width + c.width) * 0.5 - CASING_MARGIN)
        .fold(c.hearth_depth.min(ChimneyRecipe::MANTEL_OVERHANG), f32::min)
}

/// Return all three courses of the marble shelf to the plaster on both sides.
fn mantel(b: &mut Builder, f: &Frame<'_>, colliders: &mut Vec<BoxCollider>, header: f32) {
    let c = f.chimney;
    let jamb = c.firebox_width * 0.5;
    let opening = f.opening_top();
    let front = f.front();
    let wall = if f.paired() {
        f.firebox_back()
    } else {
        f.back()
    };
    let breast = c.width * 0.5;
    let scale = mantel_projection(f) / ChimneyRecipe::MANTEL_OVERHANG;
    let start = colliders.len();
    for (left, right) in [(-jamb - JAMB_WIDTH, -jamb), (jamb, jamb + JAMB_WIDTH)] {
        colliders.push(f.bounds(
            [left, front, c.hearth_height],
            [right, front + PLINTH_DEPTH, c.hearth_height + PLINTH_HEIGHT],
        ));
        colliders.push(f.bounds(
            [left, front, opening - 0.065],
            [right, front + 0.085, opening],
        ));
    }
    for (low, high, overhang) in [
        (header - 0.065, header - 0.03, 0.085),
        (header - 0.03, header, 0.135),
        (header, header + 0.10, ChimneyRecipe::MANTEL_OVERHANG),
    ] {
        let overhang = overhang * scale;
        let edge = breast + overhang;
        colliders.extend([
            f.bounds([-edge, front, low], [edge, front + overhang, high]),
            f.bounds([-edge, wall, low], [-breast, front, high]),
            f.bounds([breast, wall, low], [edge, front, high]),
        ]);
    }
    let first = b.mesh(MaterialSlot::Marble).positions.len();
    slabs::joined_boxes(b, MaterialSlot::Marble, &colliders[start..]);
    f.project_uvs(b, MaterialSlot::Marble, first);
}

/// Each room has its own iron grate, sized to the depth of its recess.
pub(super) fn grate(b: &mut Builder, f: &Frame<'_>, colliders: &mut Vec<BoxCollider>) {
    let c = f.chimney;
    let half = c.firebox_width * 0.37;
    let z = c.hearth_height;
    let mid = f.firebox_back().midpoint(f.front());
    let depth = c.firebox_depth * 0.32;
    let mut bar = |min, max| f.cube(b, MaterialSlot::Firebox, min, max);
    for edge in [mid - depth, mid + depth] {
        for x in [-half, half] {
            bar(
                [x - 0.022, edge - 0.022, z],
                [x + 0.022, edge + 0.022, z + 0.32],
            );
            bar(
                [x - 0.035, edge - 0.035, z + 0.32],
                [x + 0.035, edge + 0.035, z + 0.36],
            );
        }
        for height in [0.10, 0.18, 0.26] {
            bar(
                [-half, edge - 0.014, z + height],
                [half, edge + 0.014, z + height + 0.025],
            );
        }
    }
    for i in -4_i16..=4 {
        let x = half * f32::from(i) * 0.24;
        bar(
            [x - 0.013, mid - depth, z + 0.105],
            [x + 0.013, mid + depth, z + 0.13],
        );
    }
    colliders.push(f.bounds([-half, mid - depth, z], [half, mid + depth, z + 0.36]));
}
