//! A Palladian portico and classical mouldings on the standard occupied shell.
mod geometry;
pub(crate) mod grand_stair;
mod rooms;
pub(crate) use rooms::{HALF_WALL, Hall, RoomPlan};

use crate::{
    BuildingError, BuildingLod, BuildingRecipe, DoorStyle, Facade, OpeningDimensions, OpeningKind,
    OpeningOverride, OpeningRecipe, RoofCovering, RoofKind, StairRun, WallStyle, WindowPanes,
    collision::BoxCollider,
    geometry::{Builder, foundation::LANDING_HEIGHT},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct PalladianRecipe {
    /// Dockyard brick with alternating dressed stone returns at the corners.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub brick_walls: bool,
    /// Portico and entrance landing width as a fraction of the main façade.
    pub portico_width_ratio: f32,
    /// Projection of the entrance landing from the south wall, in metres.
    pub portico_depth: f32,
    pub columns: u8,
    pub pediment_rise: f32,
}

impl Default for PalladianRecipe {
    fn default() -> Self {
        Self {
            brick_walls: false,
            portico_width_ratio: 0.40,
            portico_depth: 3.8,
            columns: 4,
            pediment_rise: 2.1,
        }
    }
}

pub(crate) const PLASTER_WHITE: [f32; 3] = [0.90; 3];

impl BuildingRecipe {
    // Saved Palladian recipes can carry placement settings from the former wall stair.
    pub(crate) fn stair_settings(&self) -> crate::StaircaseRecipe {
        if self.palladian.is_some() {
            crate::StaircaseRecipe {
                axis: crate::StairAxis::Y,
                position: Some([0.; 2]),
                wall: None,
                enclosed: false,
                ..self.staircase
            }
        } else {
            self.staircase
        }
    }

    #[must_use]
    pub fn palladian() -> Self {
        let mut recipe = Self::procedural(28., 18.);
        recipe.name = "Palladian civic hall".into();
        // Keep the short stone returns legible on the long distant façades.
        recipe.atlas_size = 1024;
        let style = PalladianRecipe {
            brick_walls: true,
            ..PalladianRecipe::default()
        };
        recipe.palladian = Some(style);
        recipe.wall_height = 3.8;
        recipe.storeys = 2;
        recipe.wall_thickness = 0.43;
        recipe.floor_thickness = 0.24;
        recipe.chimney = None;
        recipe.staircase = recipe.stair_settings();
        recipe.staircase.width = 1.6;
        recipe.staircase.landing_depth = 1.85;
        recipe.staircase.target_riser = 0.17;
        recipe.staircase.going = 0.32;
        recipe.roof.kind = RoofKind::Hip;
        recipe.roof.covering = RoofCovering::Slate;
        recipe.roof.timber_edges = true;
        recipe.roof.rise = style.pediment_rise;
        recipe.roof.overhang = 0.28;
        recipe.roof.thickness = 0.18;
        let openings = recipe
            .opening_generation
            .as_mut()
            .expect("procedural openings");
        openings.window_spacing = 4.3;
        openings.corner_clearance = 1.15;
        openings.overrides.push(OpeningOverride {
            id: "auto-door-south".into(),
            door_style: Some(DoorStyle::FrameAndPanel),
            ..OpeningOverride::default()
        });
        recipe.opening_defaults.door = OpeningDimensions {
            width: 2.05,
            height: 3.05,
            sill: 0.,
        };
        recipe.opening_defaults.window = OpeningDimensions {
            width: 1.28,
            height: 2.02,
            sill: 0.83,
        };
        recipe.opening_defaults.window_panes = WindowPanes {
            columns: 2,
            rows: 3,
        };
        recipe.materials.wall = [0.285, 0.087, 0.051];
        recipe.materials.stone_slab = [0.525, 0.458, 0.345];
        recipe.materials.timber = [0.126, 0.069, 0.033];
        recipe.materials.trim = [0.84, 0.79, 0.68];
        recipe.materials.interior = [0.73, 0.69, 0.60];
        recipe.materials.roof = [0.085, 0.116, 0.15];
        recipe.materials.door = [0.11, 0.16, 0.15];
        recipe.materials.floor = [0.49, 0.39, 0.29];
        recipe.materials.ceiling = PLASTER_WHITE;
        recipe
    }

    #[must_use]
    pub fn palladian_palace() -> Self {
        let mut recipe = Self::palladian();
        recipe.name = "Palladian palace".into();
        recipe.staircase.width = 1.85;
        recipe.staircase.landing_depth = 2.;
        recipe.width = 38.;
        recipe.depth = 24.;
        recipe.wall_height = 4.05;
        recipe.storeys = 3;
        let style = PalladianRecipe {
            brick_walls: true,
            portico_width_ratio: 0.49,
            portico_depth: 5.1,
            columns: 6,
            pediment_rise: 3.05,
        };
        recipe.palladian = Some(style);
        recipe.roof.rise = style.pediment_rise;
        recipe.opening_defaults.door.width = 2.35;
        recipe.opening_defaults.door.height = 3.35;
        recipe.opening_defaults.window.width = 1.55;
        recipe.opening_defaults.window.height = 2.33;
        recipe.materials.trim = [0.87, 0.76, 0.60];
        recipe.materials.door = [0.19, 0.085, 0.049];
        recipe
    }
}

#[derive(Clone, Copy)]
struct Portico {
    half_width: f32,
    depth: f32,
    wall_y: f32,
    base_z: f32,
    entablature_z: f32,
    pediment_base_z: f32,
    pediment_top_z: f32,
    radius: f32,
    columns: u8,
}

fn beam_height(wall: f32) -> f32 {
    (wall * 0.09).clamp(0.4, 1.2)
}

pub(crate) fn cornice_height(recipe: &BuildingRecipe) -> f32 {
    let wall = recipe.eaves_height();
    wall + beam_height(wall).max(recipe.roof.effective_thickness())
}

impl Portico {
    fn new(recipe: &BuildingRecipe, style: PalladianRecipe) -> Self {
        // Spring the beam from the wall top, clear of every storey's window heads.
        let entablature_z = recipe.eaves_height();
        let pediment_base_z = cornice_height(recipe);
        // Retain the original column footprints and entrance clearances on saved plans.
        let shaft = entablature_z - 0.18 - beam_height(entablature_z) - LANDING_HEIGHT;
        Self {
            half_width: recipe.width * style.portico_width_ratio * 0.5,
            depth: style.portico_depth,
            wall_y: -recipe.depth * 0.5,
            base_z: LANDING_HEIGHT,
            entablature_z,
            pediment_base_z,
            pediment_top_z: pediment_base_z + style.pediment_rise,
            radius: (shaft / 18.).clamp(0.16, 0.68),
            columns: style.columns,
        }
    }

    fn base_extent(self) -> f32 {
        self.radius * 1.45
    }

    fn column_span(self) -> f32 {
        self.half_width - self.base_extent() - 0.08
    }

    fn column_spacing(self) -> f32 {
        self.column_span() * 2. / f32::from(self.columns - 1)
    }

    fn column_centres(self) -> impl Iterator<Item = [f32; 2]> {
        let y = self.wall_y - self.depth + self.base_extent() + 0.08;
        (0..self.columns).map(move |i| {
            [
                -self.column_span() + f32::from(i) * self.column_spacing(),
                y,
            ]
        })
    }
}

pub(crate) fn is_main_entrance(opening: &OpeningRecipe) -> bool {
    opening.kind == OpeningKind::Door
        && opening.facade == Facade::South
        && opening.storey == 0
        && opening.offset.abs() < 0.001
}

pub(crate) fn validate(recipe: &BuildingRecipe) -> Result<(), BuildingError> {
    let Some(style) = recipe.palladian else {
        return if recipe.roof.kind == RoofKind::Hip {
            Err(BuildingError::new(
                "roof",
                "choose the Palladian type to use a hipped roof",
            ))
        } else {
            Ok(())
        };
    };
    if recipe.church.is_some()
        || !recipe.extensions.is_empty()
        || recipe.walls.style != WallStyle::Plain
        || recipe.chimney.is_some()
        || recipe.roof.kind != RoofKind::Hip
        || recipe.roof.covering == RoofCovering::Thatch
    {
        return Err(BuildingError::new(
            "palladian",
            "the Palladian type requires plain walls and a hipped slate or metal roof",
        ));
    }
    if !recipe.foundation.stairs
        || recipe.foundation.stair_run != StairRun::Outward
        || !recipe.openings.iter().any(is_main_entrance)
    {
        return Err(BuildingError::new(
            "palladian.entrance",
            "the portico requires a centred south entrance with outward stairs",
        ));
    }
    if !(0.30..=0.70).contains(&style.portico_width_ratio)
        || !(1.5..=7.0).contains(&style.portico_depth)
        || !matches!(style.columns, 4 | 6)
        || !(0.8..=4.0).contains(&style.pediment_rise)
    {
        return Err(BuildingError::new(
            "palladian.portico",
            "use 30–70% of the façade width, 1.5–7 m depth, four or six columns, and 0.8–4 m pediment rise",
        ));
    }
    let portico = Portico::new(recipe, style);
    if portico.column_spacing() - 2. * portico.base_extent() < 1.1
        || portico.depth < 2. * portico.base_extent() + recipe.foundation.outset + 0.4
        || portico.entablature_z < 2.1
    {
        return Err(BuildingError::new(
            "palladian.portico",
            "increase the portico dimensions or reduce the column count to leave a clear entrance",
        ));
    }
    Ok(())
}

pub(crate) fn entrance_landing(
    recipe: &BuildingRecipe,
    opening: &OpeningRecipe,
) -> Option<[f32; 2]> {
    let style = recipe.palladian.filter(|_| is_main_entrance(opening))?;
    Some([
        recipe.width * style.portico_width_ratio,
        style.portico_depth,
    ])
}

pub(crate) fn exterior_bounds(recipe: &BuildingRecipe) -> Option<BoxCollider> {
    let portico = Portico::new(recipe, recipe.palladian?);
    let edge = recipe.width * 0.5 + 0.28;
    Some(BoxCollider {
        min: [-edge, portico.wall_y - portico.depth - 0.2, portico.base_z],
        max: [
            edge,
            -portico.wall_y + 0.28,
            portico.pediment_top_z + recipe.roof.effective_thickness(),
        ],
    })
}

pub(crate) fn finish_structure(
    recipe: &BuildingRecipe,
    rooms: &RoomPlan,
    structure: &mut crate::storeys::Structure,
) -> Result<usize, BuildingError> {
    let Some(style) = recipe.palladian else {
        return Ok(0);
    };
    let portico = Portico::new(recipe, style);
    let extent = portico.base_extent();
    structure
        .colliders
        .extend(portico.column_centres().map(|[x, y]| BoxCollider {
            min: [x - extent, y - extent, portico.base_z],
            max: [x + extent, y + extent, portico.entablature_z],
        }));
    if rooms.chimneys.is_empty() {
        return Ok(0);
    }
    rooms::generate(recipe, rooms, structure)
}

pub(crate) fn augment(
    recipe: &BuildingRecipe,
    rooms: &RoomPlan,
    lod: &mut BuildingLod,
    level: usize,
    roof_pitch: f32,
) {
    let Some(style) = recipe.palladian else {
        return;
    };
    let mut builder = Builder::from_lod(std::mem::take(lod));
    geometry::append(
        &mut builder,
        recipe,
        Portico::new(recipe, style),
        level,
        &rooms.shafts,
        (level == 0 && recipe.roof.has_timber_edges()).then_some(roof_pitch),
    );
    if level == 0 {
        rooms::trim::append(&mut builder, recipe, rooms);
    } else {
        for chimney in &rooms.chimneys {
            chimney.stack(&mut builder, recipe, None);
        }
    }
    *lod = builder.finish();
}
