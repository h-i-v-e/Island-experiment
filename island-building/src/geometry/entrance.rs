//! Exterior door leaves share the dimensions of one framed opening at every LOD.
use super::{DOOR_EDGE_CLEARANCE, DOOR_FLOOR_CLEARANCE, DOOR_JAMB_CLEARANCE, door_leaf_at};
use crate::{BuildingRecipe, DoorDescriptor, HingeSide, OpeningRecipe};

#[derive(Clone, Copy)]
pub(crate) struct LeafSpan {
    /// Distance from the left jamb along the facade tangent.
    pub start: f32,
    pub width: f32,
    pub hinge: HingeSide,
}

pub(crate) struct LeafLayout {
    first: LeafSpan,
    second: Option<LeafSpan>,
}

impl LeafLayout {
    pub fn spans(self) -> impl Iterator<Item = LeafSpan> {
        std::iter::once(self.first).chain(self.second)
    }

    pub fn at(self, x: f32) -> LeafSpan {
        self.second
            .filter(|span| x >= span.start)
            .unwrap_or(self.first)
    }
}

pub(crate) fn layout(recipe: &BuildingRecipe, opening: &OpeningRecipe) -> LeafLayout {
    let paired = (recipe.palladian.is_some() && crate::palladian::is_main_entrance(opening))
        || recipe
            .warehouse
            .as_ref()
            .is_some_and(|store| store.is_gate(&opening.id));
    let width = if paired {
        opening.width * 0.5
    } else {
        opening.width
    };
    let first = LeafSpan {
        start: 0.,
        width,
        hinge: if paired {
            HingeSide::Left
        } else {
            opening.hinge
        },
    };
    let second = paired.then_some(LeafSpan {
        start: width,
        width,
        hinge: HingeSide::Right,
    });
    LeafLayout { first, second }
}

pub(crate) fn leaves<'a>(
    recipe: &'a BuildingRecipe,
    opening: &'a OpeningRecipe,
) -> impl Iterator<Item = DoorDescriptor> + 'a {
    layout(recipe, opening).spans().map(move |span| {
        let right = span.hinge == HingeSide::Right;
        let tangent = opening.facade.tangent();
        let angle = tangent[1].atan2(tangent[0]) + if right { std::f32::consts::PI } else { 0. };
        let centre = opening.offset + (span.start + (span.width - opening.width) * 0.5);
        let jamb = span.width * 0.5 - DOOR_EDGE_CLEARANCE;
        let hinge = opening.facade.point(
            recipe,
            centre + if right { jamb } else { -jamb },
            DOOR_FLOOR_CLEARANCE,
            recipe.wall_thickness + DOOR_JAMB_CLEARANCE,
        );
        // Retain the authored hinge's saved state when a single door becomes a pair.
        let id = if opening.hinge == span.hinge {
            opening.id.clone()
        } else {
            let side = if right { "right" } else { "left" };
            let mut id = format!("{}-{side}", opening.id);
            while recipe.openings.iter().any(|other| other.id == id) {
                id.push_str("-leaf");
            }
            id
        };
        door_leaf_at(
            id,
            [span.width, opening.height],
            hinge,
            [
                angle,
                opening.swing_degrees.to_radians() * if right { -1. } else { 1. },
            ],
            opening.door_style,
            true,
            if right { 0.5 } else { -0.5 },
        )
    })
}
