//! Fit a rectangular hall with one clear gallery width on both sides and across the rear.
use super::{CASING, HALF_WALL, ROOM_DEPTH, WALKWAY};
use crate::openings::bay_id;
use crate::{BuildingError, BuildingRecipe, Facade, OpeningKind, OpeningRecipe, StaircaseLayout};
use std::borrow::Cow;

#[derive(Clone, Copy)]
pub(crate) struct Hall {
    pub(super) side: f32,
    pub(super) rear: f32,
    pub(super) gallery_start: f32,
}

/// Distances from the entrance centreline. Both sides and both façades must admit the same wall line.
struct Bay {
    index: usize,
    centre: f32,
    clearance: f32,
    travel: [f32; 2],
}

impl Bay {
    fn new(recipe: &BuildingRecipe, index: usize, opening: &OpeningRecipe) -> Self {
        let centre = opening.offset.abs();
        let mut bay = Self {
            index,
            centre,
            clearance: opening.width * 0.5 + HALF_WALL + 0.12,
            travel: [centre; 2],
        };
        let Some(settings) = &recipe.opening_generation else {
            return bay;
        };
        if opening.kind != OpeningKind::Window {
            return bay;
        }
        // A wall adjustment must fit the widest window and every neighbour in
        // the vertical stack. A fixed position on any floor pins the whole bay.
        let id = bay_id(&opening.id);
        let width = recipe
            .openings
            .iter()
            .filter(|o| bay_id(&o.id) == id)
            .map(|o| o.width)
            .fold(opening.width, f32::max);
        bay.clearance = width * 0.5 + HALF_WALL + 0.12;
        if settings
            .overrides
            .iter()
            .any(|o| bay_id(&o.id) == id && (o.offset.is_some() || o.facade.is_some()))
        {
            return bay;
        }
        let direction = opening.offset.signum();
        let corner = settings.corner_clearance.max(recipe.wall_thickness + 0.12) + 0.001;
        let mut travel = [0., recipe.width * 0.5 - corner - width * 0.5];
        for other in recipe
            .openings
            .iter()
            .filter(|o| o.facade == opening.facade && bay_id(&o.id) != id)
        {
            let delta = other.offset * direction - centre;
            // Share the free space between neighbours so simultaneous adjustments cannot overlap.
            let spare = (delta.abs() - (width + other.width) * 0.5 - 0.30).max(0.) * 0.5;
            if delta < 0. {
                travel[0] = travel[0].max(centre - spare);
            } else {
                travel[1] = travel[1].min(centre + spare);
            }
        }
        bay.travel = [travel[0].min(centre), travel[1].max(centre)];
        bay
    }

    fn offset_clear_of(&self, wall: f32) -> f32 {
        let inner = wall - self.clearance;
        let outer = wall + self.clearance;
        if self.centre <= inner || self.centre >= outer {
            return self.centre;
        }
        if inner >= self.travel[0] - 0.00001
            && (outer > self.travel[1] + 0.00001 || self.centre - inner <= outer - self.centre)
        {
            inner
        } else {
            outer
        }
    }
}

impl Hall {
    pub(crate) fn fit(
        recipe: &mut Cow<'_, BuildingRecipe>,
        stairs: &StaircaseLayout,
    ) -> Result<Option<Self>, BuildingError> {
        if !stairs.grand {
            return Ok(None);
        }
        let north = recipe.depth * 0.5 - recipe.wall_thickness;
        let outside = recipe.width * 0.5 - recipe.wall_thickness;
        let side_rail = stairs.bounds.max[0].max(-stairs.bounds.min[0]);
        let rear_rail = stairs.bounds.max[1];
        // Measure each setback from the outer post face to the partition centreline.
        let target = WALKWAY + CASING + HALF_WALL;
        let limit = (outside - side_rail).min(north - rear_rail) - ROOM_DEPTH - HALF_WALL;
        let bays: Vec<_> = recipe
            .openings
            .iter()
            .enumerate()
            .filter(|(_, o)| matches!(o.facade, Facade::South | Facade::North))
            .map(|(index, opening)| Bay::new(recipe, index, opening))
            .collect();
        // A fixed opening can require a wider gallery. Move all three walls out together.
        let blocked: Vec<_> = bays
            .iter()
            .map(|bay| {
                let [low, high] = bay.travel;
                [
                    high - bay.clearance - side_rail,
                    low + bay.clearance - side_rail,
                ]
            })
            .collect();
        let Some(setback) = super::nearest_clear(target, [target, limit], &blocked) else {
            return Err(BuildingError::new(
                "palladian.rooms",
                concat!(
                    "The stair hall needs equal galleries at least two metres wide, usable side and rear rooms, ",
                    "and space between front and rear openings. Adjust the footprint, staircase or fixed openings."
                ),
            ));
        };
        let side = side_rail + setback;
        for bay in bays {
            let offset = bay.offset_clear_of(side);
            if (offset - bay.centre).abs() > 0.00001 {
                let opening = &mut recipe.to_mut().openings[bay.index];
                opening.offset = offset.copysign(opening.offset);
            }
        }
        Ok(Some(Self {
            side,
            rear: rear_rail + setback,
            gallery_start: stairs.opening.min[1],
        }))
    }
}
