//! A run of hearths on an interior wall with one vertical masonry stack.
use super::{Builder, Frame, floor_fireplace, roof_stack};
use crate::{
    BuildingRecipe, ChimneyRecipe, Facade, MaterialSlot,
    collision::BoxCollider,
    geometry::{hip_roof, slabs},
    palladian::HALF_WALL,
};
use serde::{Deserialize, Serialize};

const JAMB_WIDTH: f32 = 0.21;
const PLINTH_DEPTH: f32 = 0.08;
const PLINTH_HEIGHT: f32 = 0.16;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct SharedChimney {
    pub centre: [f32; 2],
    /// Direction from the firebox into the first room.
    pub facing: Facade,
    pub width: f32,
    pub double_sided: bool,
}

impl SharedChimney {
    const FIREBOX_DEPTH: f32 = 0.55;
    const HEARTH_DEPTH: f32 = 0.25;
    pub(crate) const HEARTH_HEIGHT: f32 = 0.12;
    pub(crate) const SINGLE_DEPTH: f32 = Self::FIREBOX_DEPTH + 0.18;
    pub(crate) const PAIRED_HEARTH_EXTENT: f32 =
        HALF_WALL + Self::FIREBOX_DEPTH + Self::HEARTH_DEPTH;
    pub(crate) const MANTEL_OVERHANG: f32 = 0.20;

    fn dimensions(&self) -> ChimneyRecipe {
        // Deepen the room recesses independently of the shaft above the hood.
        let (depth, stack_depth) = if self.double_sided {
            (2. * (HALF_WALL + Self::FIREBOX_DEPTH), 0.74)
        } else {
            (Self::SINGLE_DEPTH, 0.48)
        };
        ChimneyRecipe {
            width: self.width,
            depth,
            firebox_width: self.width * 0.62,
            firebox_height: 0.96,
            firebox_depth: Self::FIREBOX_DEPTH,
            hearth_depth: Self::HEARTH_DEPTH,
            hearth_height: Self::HEARTH_HEIGHT,
            stack_width: self.width * 0.60,
            stack_depth,
            height_above_roof: 1.35,
            ..ChimneyRecipe::default()
        }
    }

    fn frame<'a>(
        &'a self,
        recipe: &'a BuildingRecipe,
        chimney: &'a ChimneyRecipe,
        storey: u8,
    ) -> Frame<'a> {
        Frame {
            shared: Some(self),
            stack_uv: false,
            recipe,
            chimney,
            storey,
        }
    }

    /// The hearth, plaster breast and opening including both marble jamb bases.
    pub(crate) fn trim_bounds(&self, recipe: &BuildingRecipe) -> [BoxCollider; 3] {
        let chimney = self.dimensions();
        let frame = self.frame(recipe, &chimney, 0);
        let half = chimney.width * 0.5;
        let breast = frame.bounds(
            [-half, frame.back(), 0.],
            [half, frame.front(), recipe.wall_height],
        );
        let edge = chimney.firebox_width * 0.5 + JAMB_WIDTH;
        let back = if self.double_sided {
            frame.back() - PLINTH_DEPTH
        } else {
            frame.back()
        };
        let surround = frame.bounds(
            [-edge, back, chimney.hearth_height],
            [
                edge,
                frame.front() + PLINTH_DEPTH,
                chimney.hearth_height + PLINTH_HEIGHT,
            ],
        );
        [frame.hearth(), breast, surround]
    }

    /// Shaft footprint and top of the coping, measured from the ground floor.
    #[must_use]
    pub fn stack_bounds(&self, recipe: &BuildingRecipe) -> BoxCollider {
        let chimney = self.dimensions();
        let frame = self.frame(recipe, &chimney, 0);
        let mut bounds = frame.shaft_footprint();
        // On a hip the highest point under a stack can lie between its corners.
        let closest = |axis: usize| 0_f32.clamp(bounds.min[axis], bounds.max[axis]);
        bounds.max[2] =
            hip_roof::height_at(recipe, closest(0), closest(1)) + chimney.height_above_roof;
        bounds
    }

    pub(crate) fn fireplace(
        &self,
        builder: &mut Builder,
        recipe: &BuildingRecipe,
        storey: u8,
        colliders: &mut Vec<BoxCollider>,
    ) {
        let chimney = self.dimensions();
        let frame = self.frame(recipe, &chimney, storey);
        floor_fireplace(builder, &frame, colliders);
    }

    pub(crate) fn stack(
        &self,
        builder: &mut Builder,
        recipe: &BuildingRecipe,
        colliders: Option<&mut Vec<BoxCollider>>,
    ) {
        let chimney = self.dimensions();
        let frame = Frame {
            stack_uv: true,
            ..self.frame(recipe, &chimney, 0)
        };
        roof_stack(builder, &frame, self.stack_bounds(recipe).max[2], colliders);
    }
}

/// Return all three courses of the marble shelf to the plaster on both sides.
pub(super) fn mantel(
    b: &mut Builder,
    f: &Frame<'_>,
    colliders: &mut Vec<BoxCollider>,
    header: f32,
) {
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
        (header, header + 0.10, SharedChimney::MANTEL_OVERHANG),
    ] {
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
