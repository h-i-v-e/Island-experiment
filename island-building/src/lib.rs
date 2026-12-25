//! Deterministic building recipes, structural geometry, collision, and exterior baking.
#![allow(clippy::missing_errors_doc, clippy::missing_panics_doc)]
pub mod bake;
pub mod church;
pub mod collision;
pub use church::{ChurchLayout, ChurchRecipe, ChurchTowerStyle};
mod decoration_anchors;
pub mod document;
pub mod export;
pub mod extensions;
pub mod foundation_stone;
pub use extensions::{ExtensionKind, ExtensionLayout, ExtensionRecipe};
pub(crate) mod finalize;
pub mod geometry;
pub mod grub;
pub use grub::GrubFilter;
#[cfg(feature = "bevy")]
pub mod interaction;
pub mod layout;
mod lighthouse;
pub use lighthouse::LighthouseRecipe;
pub mod lod;
pub mod materials;
pub mod model;
mod native;
pub mod openings;
pub use openings::{OpeningDefaults, OpeningDimensions, OpeningGeneration, OpeningOverride};
mod palladian;
pub use palladian::PalladianRecipe;
pub mod recipe;
pub mod stairs;
pub mod terrain_support;
pub mod town;
pub use stairs::{
    StairAxis, StaircaseLayout, StaircaseRecipe, StairwellDoorway, StairwellEnclosure,
    StairwellLayout, StairwellSide,
};
#[cfg(feature = "bevy")]
pub mod render;
pub(crate) mod storeys;
#[cfg(feature = "studio")]
pub mod studio;
pub mod units;
pub mod validation;
mod warehouse;
pub use warehouse::WarehouseRecipe;
mod window_panes;
pub use model::*;
pub use recipe::*;
pub use validation::validate as validate_recipe;
pub use validation::{BuildingError, Diagnostic, validate};
pub use window_panes::WindowPanes;

/// Resolve and generate one self-contained prototype with the built-in material set.
pub fn generate(recipe: &BuildingRecipe) -> Result<BuildingPrototype, BuildingError> {
    generate_with_base(recipe, std::path::Path::new("."))
}
/// Resolve material recipe references relative to the owning building document.
pub fn generate_with_base(
    recipe: &BuildingRecipe,
    base: &std::path::Path,
) -> Result<BuildingPrototype, BuildingError> {
    let resolved = openings::resolve(recipe)?;
    validation::validate_structure(resolved.as_ref())?;
    if let Some(tower) = resolved.lighthouse {
        return lighthouse::generate(resolved, tower, base);
    }
    if resolved.church.is_some() {
        return church::generate(resolved.as_ref(), base);
    }
    if !resolved.extensions.is_empty() {
        return extensions::generate(resolved.as_ref(), base);
    }
    generate_standard(resolved, base)
}

fn fit_floor_plan(
    recipe: &mut std::borrow::Cow<'_, BuildingRecipe>,
    base: &std::path::Path,
) -> Result<(Option<StaircaseLayout>, palladian::RoomPlan), BuildingError> {
    let placement = stairs::resolve_placement(recipe.as_ref(), base)?;
    let hall = if let Some(stairs) = &placement {
        openings::apply_entrance_offsets(recipe, &stairs.entrance_offsets);
        if stairs.layout.cargo_wells.is_empty() {
            stairs::fit_windows(recipe, &stairs.layout);
        }
        palladian::Hall::fit(recipe, &stairs.layout)?
    } else {
        None
    };
    validation::validate_structure(recipe.as_ref())?;
    let rooms = hall
        .map(|hall| palladian::RoomPlan::new(recipe, hall))
        .unwrap_or_default();
    Ok((placement.map(|p| p.layout), rooms))
}

pub(crate) fn generate_standard(
    mut resolved: std::borrow::Cow<'_, BuildingRecipe>,
    base: &std::path::Path,
) -> Result<BuildingPrototype, BuildingError> {
    // Older Palladian recipes stored an independent (usually lower) hip rise.
    if let Some(style) = resolved.palladian
        && resolved.roof.rise.to_bits() != style.pediment_rise.to_bits()
    {
        resolved.to_mut().roof.rise = style.pediment_rise;
    }
    // Older Palladian documents stored the original floorboard tint explicitly.
    if resolved.palladian.is_some()
        && resolved.materials.ceiling_recipe.is_none()
        && resolved.materials.ceiling.map(f32::to_bits) == [0.74_f32, 0.69, 0.59].map(f32::to_bits)
    {
        resolved.to_mut().materials.ceiling = palladian::PLASTER_WHITE;
    }
    let (staircase, rooms) = fit_floor_plan(&mut resolved, base)?;
    let recipe = resolved.as_ref();
    let mut layout = layout::resolve(recipe, staircase);
    let roof_pitch = if recipe.roof.covering == RoofCovering::Slate {
        units::MaterialGrid::load(recipe, base, MaterialSlot::Roof)?.metres[0]
    } else {
        0.25
    };
    let mut structure = storeys::near(recipe, roof_pitch, layout.staircase.as_ref(), &rooms.shafts);
    layout.room_count += palladian::finish_structure(recipe, &rooms, &mut structure)?;
    validation::validate_door_swings(&structure.doors, &structure.colliders)?;
    let materials = materials::generate(recipe, base)?;
    let mut middle = lod::middle(recipe);
    let mut distant = lod::distant(recipe);
    let quoins = recipe
        .has_stone_corners()
        .then(|| geometry::quoins::Quoins::new(recipe, None));
    if let Some(corners) = &quoins {
        corners.append(recipe, &mut structure.near, true);
        corners.append(recipe, &mut middle, false);
    }
    for (level, lod) in [&mut structure.near, &mut middle, &mut distant]
        .into_iter()
        .enumerate()
    {
        palladian::augment(recipe, &rooms, lod, level, roof_pitch);
        finalize::lod(lod);
    }
    for shaft in &rooms.shafts {
        layout.bounds_max[2] = layout.bounds_max[2].max(shaft.max[2]);
    }
    layout.shared_chimneys = rooms.chimneys;
    for door in &mut structure.doors {
        finalize::door(door);
    }
    let atlas = bake::bake(recipe, &materials, quoins.as_ref());
    let hash = materials::prototype_hash(recipe, &materials)?;
    Ok(BuildingPrototype {
        recipe: recipe.clone(),
        layout,
        lods: [structure.near, middle, distant],
        doors: structure.doors,
        colliders: structure.colliders,
        support_colliders: structure.supports,
        stair_colliders: geometry::foundation::stair_colliders(recipe),
        atlas,
        materials,
        hash,
    })
}
