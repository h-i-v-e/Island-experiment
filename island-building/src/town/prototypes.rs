use super::{TownError, TownOutput, TownPrototype};
use crate::{
    BuildingError, BuildingPrototype, BuildingRecipe, MaterialSlot, collision::BoxCollider,
};
use rayon::prelude::*;
use std::path::Path;

pub(super) struct PrototypePool {
    slots: Vec<PrototypeSlot>,
    parallel_builds: bool,
}

pub(super) struct PrototypeSlot {
    pub recipe: BuildingRecipe,
    pub foundations: Vec<BoxCollider>,
    building: Option<Result<BuildingPrototype, BuildingError>>,
}

impl PrototypePool {
    pub fn new(parallel_builds: bool) -> Self {
        Self {
            slots: Vec::new(),
            parallel_builds,
        }
    }

    pub fn prepare(&mut self, mut recipe: BuildingRecipe, shared: bool) -> usize {
        // One material serves all terrain-fitted stone, independent of entry ID.
        recipe.materials.foundation_recipe = None;
        if shared && let Some(index) = self.slots.iter().position(|slot| slot.recipe == recipe) {
            return index;
        }
        let index = self.slots.len();
        self.slots.push(PrototypeSlot {
            foundations: crate::terrain_support::foundation_footprints(&recipe),
            recipe,
            building: None,
        });
        index
    }

    pub fn get_mut(&mut self, index: usize) -> &mut PrototypeSlot {
        &mut self.slots[index]
    }

    pub fn prepare_ring(&mut self, base: &Path, needed: impl Iterator<Item = usize>) {
        if !self.parallel_builds {
            return;
        }
        let mut selected = vec![false; self.slots.len()];
        for index in needed {
            selected[index] = self.slots[index].building.is_none();
        }
        self.slots
            .par_iter_mut()
            .zip(selected)
            .for_each(|(slot, selected)| {
                if selected {
                    let _ = slot.generate(base);
                }
            });
    }

    pub fn finish(mut self, output: &mut TownOutput) {
        let mut prototype_indices = vec![None; self.slots.len()];
        for instance in &mut output.instances {
            let slot = &mut self.slots[instance.prototype_index];
            instance.prototype_index = *prototype_indices[instance.prototype_index]
                .get_or_insert_with(|| {
                    let mut prototype = slot
                        .building
                        .take()
                        .expect("used prototype was generated")
                        .expect("used prototype was valid");
                    if output.support_material.is_none()
                        && let Some(index) = prototype
                            .materials
                            .iter()
                            .position(|material| material.slot == MaterialSlot::Foundation)
                    {
                        output.support_material = Some(prototype.materials.remove(index));
                    }
                    crate::terrain_support::remove_supports(&mut prototype);
                    prototype
                        .materials
                        .retain(|material| material.slot != MaterialSlot::Foundation);
                    let index = output.prototypes.len();
                    output.prototypes.push(TownPrototype {
                        entry_id: instance.entry_id.clone(),
                        building: prototype,
                    });
                    index
                });
        }
    }
}

impl PrototypeSlot {
    fn generate(&mut self, base: &Path) -> &Result<BuildingPrototype, BuildingError> {
        self.building
            .get_or_insert_with(|| crate::generate_with_base(&self.recipe, base))
    }

    pub fn resolved_recipe(&mut self, base: &Path, id: &str) -> Result<&BuildingRecipe, TownError> {
        self.generate(base)
            .as_ref()
            .map(|prototype| &prototype.recipe)
            .map_err(|error| TownError::Building {
                entry: id.into(),
                reason: error.to_string(),
            })
    }
}
