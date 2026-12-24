//! A run of hearths on an interior wall with one vertical masonry stack.
use super::{
    Builder, Frame,
    fittings::{JAMB_WIDTH, PLINTH_DEPTH, PLINTH_HEIGHT},
    floor_fireplace, roof_stack,
};
use crate::{
    BuildingRecipe, ChimneyRecipe, Facade, collision::BoxCollider, geometry::hip_roof,
    palladian::HALF_WALL,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct SharedChimney {
    pub centre: [f32; 2],
    /// Direction from the firebox into the first room.
    pub facing: Facade,
    pub width: f32,
    pub double_sided: bool,
}

impl SharedChimney {
    pub(crate) const SINGLE_DEPTH: f32 = ChimneyRecipe::STANDARD.depth;
    pub(crate) const PAIRED_HEARTH_EXTENT: f32 =
        HALF_WALL + ChimneyRecipe::STANDARD.firebox_depth + ChimneyRecipe::STANDARD.hearth_depth;

    fn dimensions(&self) -> ChimneyRecipe {
        // Deepen the room recesses independently of the shaft above the hood.
        let (depth, stack_depth) = if self.double_sided {
            (
                2. * (HALF_WALL + ChimneyRecipe::STANDARD.firebox_depth),
                0.74,
            )
        } else {
            (Self::SINGLE_DEPTH, 0.48)
        };
        ChimneyRecipe {
            width: self.width,
            depth,
            firebox_width: self.width * 0.62,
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
