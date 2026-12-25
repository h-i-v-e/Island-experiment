use super::{
    ClearanceRect, TownCatalogueEntry, TownError, TownInput, TownMouth, TownOutput, TownRecipe,
    TownSettings, TownSettlement, TownSettlementKind, input,
    placement::{self, PreparedPierLanding, Random, Site, SiteOrigin, colony, entry_seed},
    prototypes::PrototypePool,
    rivers, roads, wheat,
};
use crate::BuildingRecipe;
use motu::{
    piers::PierLayout,
    roads::{MAX_ROAD_EDGES, RoadNetwork},
};
use std::{borrow::Cow, path::Path};

struct Catalogue<'a> {
    entries: &'a [TownCatalogueEntry],
    settings: TownSettings,
    prototype_indices: Vec<usize>,
}

impl<'a> Catalogue<'a> {
    fn prepare(
        recipe: &'a TownRecipe,
        buildings: Vec<Cow<'_, BuildingRecipe>>,
        legacy_seed: Option<u64>,
        shoulder: Option<f32>,
        pool: &mut PrototypePool,
    ) -> Self {
        let prototype_indices = recipe
            .catalogue
            .iter()
            .zip(buildings)
            .map(|(entry, building)| {
                let mut building = building.into_owned();
                // Preserve the single-town variant sequence. Shared prototypes
                // use the authored appearance seed, independent of catalogue IDs.
                if let Some(seed) = legacy_seed {
                    building.seed = Random(entry_seed(seed, &entry.id) ^ building.seed).next();
                }
                pool.prepare(building, legacy_seed.is_none())
            })
            .collect();
        let mut settings = recipe.settings.clone();
        if let (Some(roads), Some(shoulder)) = (&mut settings.roads, shoulder) {
            roads.shoulder = shoulder;
        }
        Self {
            entries: &recipe.catalogue,
            settings,
            prototype_indices,
        }
    }
}

pub(crate) fn generate(
    capital: &TownRecipe,
    village: Option<&TownRecipe>,
    input: &TownInput,
    piers: &[PierLayout],
    base: &Path,
    cancelled: &impl Fn() -> bool,
    parallel_builds: bool,
) -> Result<TownOutput, TownError> {
    input::validate_terrain(input)?;
    let capital_buildings = input::validate_recipe(capital)?;
    let village_buildings = village.map(input::validate_recipe).transpose()?;
    if cancelled() {
        return Err(TownError::Cancelled);
    }
    let mut output = TownOutput {
        tile_seed: input.tile_seed,
        ..TownOutput::default()
    };
    let mouths = mouths(input, village.is_some());
    let Some(capital_mouth) = mouths.first() else {
        return Ok(output);
    };
    output.mouth = Some(*capital_mouth);

    // The aggregate native road format carries a single shoulder width.
    let shoulder = capital
        .settings
        .roads
        .or_else(|| village.and_then(|recipe| recipe.settings.roads))
        .map(|roads| roads.shoulder);
    let mut pool = PrototypePool::new(parallel_builds);
    let capital = Catalogue::prepare(
        capital,
        capital_buildings,
        village.is_none().then_some(input.tile_seed),
        shoulder,
        &mut pool,
    );
    let village = village.zip(village_buildings).map(|(recipe, buildings)| {
        Catalogue::prepare(recipe, buildings, None, shoulder, &mut pool)
    });
    let mut field_sites = Vec::with_capacity(mouths.len());
    for (index, mouth) in mouths.into_iter().enumerate() {
        if cancelled() {
            return Err(TownError::Cancelled);
        }
        let (kind, catalogue, seed) = if index == 0 {
            (TownSettlementKind::Capital, &capital, input.tile_seed)
        } else {
            let [x, y] = mouth.position.map(|point| u64::from(point.to_bits()));
            let seed = Random(input.tile_seed ^ (x << 32 | y)).next();
            (
                TownSettlementKind::Village,
                village.as_ref().expect("village catalogue"),
                seed,
            )
        };
        let site = Site {
            catalogue: catalogue.entries,
            settings: &catalogue.settings,
            input,
            mouth,
            seed,
            reservations: &output.clearance,
            origin: SiteOrigin::River,
            prepared_pier: None,
            base,
            cancelled,
            prototype_indices: &catalogue.prototype_indices,
            piers: if index == 0 { piers } else { &[] },
        };
        let mut planned = placement::generate(&site, &mut pool)?;
        if cancelled() {
            return Err(TownError::Cancelled);
        }
        // Keep every outlet in the result even if the whole site won't fit in
        // the aggregate terrain edit. Keep connected sites together.
        if village.is_some() && !fits_terrain_limits(&output, &planned) {
            planned = TownOutput {
                skipped_count: planned.skipped_count
                    + u32::try_from(planned.instances.len()).expect("up to 256 copies per site"),
                ..TownOutput::default()
            };
        }
        output.settlements.push(TownSettlement {
            kind,
            river_index: mouth.river_index,
            mouth: mouth.position,
            centre: planned.centre,
            building_count: planned.instances.len(),
            skipped_count: planned.skipped_count,
        });
        if index == 0 {
            output.centre = planned.centre;
            output.pier_layout = planned.pier_layout;
        }
        field_sites.push(wheat::Site {
            settings: &catalogue.settings,
            rows: planned
                .roads
                .as_ref()
                .map_or_else(Vec::new, roads::field_rows),
        });
        append_site(&mut output, planned, catalogue, index)?;
    }
    pool.finish(&mut output);
    output.wheat_fields = wheat::generate(&output, &field_sites, input, cancelled)?;
    Ok(output)
}

pub(crate) fn generate_pier_village(
    recipe: &TownRecipe,
    input: &TownInput,
    landing: [f32; 2],
    pier: Option<PreparedPierLanding>,
    roads_enabled: bool,
    reservations: &[ClearanceRect],
    base: &Path,
) -> Result<TownOutput, TownError> {
    input::validate_terrain(input)?;
    let buildings = input::validate_recipe(recipe)?;
    if !landing.iter().all(|coordinate| coordinate.is_finite()) {
        return Err(TownError::InvalidInput(
            "pier landing must be finite".into(),
        ));
    }

    let mut pool = PrototypePool::new(true);
    let mut catalogue = Catalogue::prepare(recipe, buildings, None, None, &mut pool);
    if !roads_enabled {
        catalogue.settings.roads = None;
    }
    catalogue.settings.town_radius = catalogue.settings.town_radius.min(45.);
    catalogue.settings.site_search_radius = catalogue.settings.site_search_radius.clamp(100., 200.);
    let mouth = TownMouth {
        river_index: 0,
        position: landing,
        upstream: [landing[0], landing[1] + 1.],
        river_length: 0.,
    };
    let site = Site {
        catalogue: catalogue.entries,
        settings: &catalogue.settings,
        input,
        mouth,
        seed: entry_seed(input.tile_seed, "pier-village"),
        reservations,
        origin: SiteOrigin::Pier,
        prepared_pier: pier,
        base,
        cancelled: &|| false,
        prototype_indices: &catalogue.prototype_indices,
        piers: &[],
    };
    let planned = placement::generate(&site, &mut pool)?;
    finish_village(input, landing, planned, &catalogue, pool)
}

pub(crate) fn generate_colony_village(
    recipe: &TownRecipe,
    input: &TownInput,
    flag: [f32; 2],
    mut reservations: Vec<ClearanceRect>,
    base: &Path,
) -> Result<TownOutput, TownError> {
    input::validate_terrain(input)?;
    let buildings = input::validate_recipe(recipe)?;
    let common = colony::common(input, &recipe.settings, flag, &reservations)?;
    reservations.push(common);

    let mut pool = PrototypePool::new(false);
    let mut catalogue = Catalogue::prepare(recipe, buildings, None, None, &mut pool);
    catalogue.settings.roads.get_or_insert_default();
    let mut site = Site {
        catalogue: catalogue.entries,
        settings: &catalogue.settings,
        input,
        mouth: TownMouth {
            river_index: 0,
            position: flag,
            upstream: flag,
            river_length: 0.,
        },
        seed: entry_seed(input.tile_seed, "colony-village"),
        reservations: &reservations,
        origin: SiteOrigin::Common { yaw: 0. },
        prepared_pier: None,
        base,
        cancelled: &|| false,
        prototype_indices: &catalogue.prototype_indices,
        piers: &[],
    };
    // A quarter turn repeats the square. Reuse any resolved prototypes when
    // trying intermediate headings on a bank or a narrow strip of dry ground.
    for yaw in [0., 2., 1., 3.] {
        site.origin = SiteOrigin::Common {
            yaw: yaw * std::f32::consts::FRAC_PI_8,
        };
        let mut planned = placement::generate(&site, &mut pool)?;
        if planned.instances.len() >= 2 && colony::within_boundary(&planned, flag) {
            planned.clearance.push(common);
            // Roadside props must also leave the common, landing and water free.
            planned.routing_blockers.extend_from_slice(&reservations);
            return finish_village(input, flag, planned, &catalogue, pool);
        }
    }
    Err(TownError::InvalidInput(
        "colony needs two buildings with street access around the flag".into(),
    ))
}

fn finish_village(
    input: &TownInput,
    centre: [f32; 2],
    planned: TownOutput,
    catalogue: &Catalogue<'_>,
    pool: PrototypePool,
) -> Result<TownOutput, TownError> {
    let mut output = TownOutput {
        tile_seed: input.tile_seed,
        centre: planned.centre,
        pier_access_connected: planned.pier_access_connected,
        ..TownOutput::default()
    };
    if !planned.instances.is_empty() {
        output.settlements.push(TownSettlement {
            kind: TownSettlementKind::Village,
            river_index: 0,
            mouth: centre,
            centre: planned.centre,
            building_count: planned.instances.len(),
            skipped_count: planned.skipped_count,
        });
        append_site(&mut output, planned, catalogue, 0)?;
        pool.finish(&mut output);
    }
    Ok(output)
}

fn mouths(input: &TownInput, multiple: bool) -> Vec<TownMouth> {
    if multiple {
        rivers::settlement_mouths(input)
    } else {
        rivers::longest_mouth(input).into_iter().collect()
    }
}

pub(crate) fn capital_mouth(
    input: &TownInput,
    multiple: bool,
) -> Result<Option<TownMouth>, TownError> {
    input::validate_terrain(input)?;
    Ok(mouths(input, multiple).into_iter().next())
}

fn fits_terrain_limits(output: &TownOutput, site: &TownOutput) -> bool {
    let roads = || output.roads.iter().chain(&site.roads);
    output.clearance.len() + site.clearance.len() <= 4096
        && roads().map(|network| network.strips.len()).sum::<usize>() <= MAX_ROAD_EDGES
        && roads()
            .map(|network| network.junctions.len())
            .sum::<usize>()
            <= 8192
        && roads()
            .flat_map(|network| &network.strips)
            .map(|strip| strip.stations.len())
            .sum::<usize>()
            <= 65_536
}

fn append_site(
    output: &mut TownOutput,
    mut site: TownOutput,
    catalogue: &Catalogue<'_>,
    settlement_index: usize,
) -> Result<(), TownError> {
    for instance in &mut site.instances {
        let entry = instance.prototype_index;
        instance.prototype_index = catalogue.prototype_indices[entry];
        instance.settlement_index = settlement_index;
        instance.entry_id.clone_from(&catalogue.entries[entry].id);
    }
    for exit in &mut site.road_exits {
        exit.settlement_index = settlement_index;
    }
    let offset = placement::support_index_offset(&output.supports, &site.supports)?;
    output
        .supports
        .positions
        .append(&mut site.supports.positions);
    output.supports.normals.append(&mut site.supports.normals);
    output.supports.uvs.append(&mut site.supports.uvs);
    output.supports.indices.extend(
        site.supports
            .indices
            .into_iter()
            .map(|index| index + offset),
    );
    output
        .supports_grub_positions
        .append(&mut site.supports_grub_positions);
    output.support_colliders.append(&mut site.support_colliders);
    output.stair_colliders.append(&mut site.stair_colliders);
    output.stair_feet.append(&mut site.stair_feet);
    output.footpath_blockers.append(&mut site.footpath_blockers);
    output.clearance.append(&mut site.clearance);
    output.routing_blockers.append(&mut site.routing_blockers);
    output.instances.append(&mut site.instances);
    output.road_exits.append(&mut site.road_exits);
    output.bridge_candidates.append(&mut site.bridge_candidates);
    output.skipped_count += site.skipped_count;
    if let Some(roads) = site.roads {
        if let Some(existing) = &mut output.roads {
            append_roads(existing, roads);
        } else {
            output.roads = Some(roads);
        }
    }
    Ok(())
}

fn append_roads(target: &mut RoadNetwork, mut source: RoadNetwork) {
    let node_offset = target
        .strips
        .iter()
        .map(|strip| strip.start.max(strip.end))
        .max()
        .map_or(0, |node| node + 1);
    let source_offset = target
        .strips
        .iter()
        .map(|strip| strip.source)
        .max()
        .map_or(0, |source| source + 1);
    for strip in &mut source.strips {
        strip.start += node_offset;
        strip.end += node_offset;
        strip.source += source_offset;
    }
    for junction in &mut source.junctions {
        junction.node += node_offset;
    }
    target.strips.append(&mut source.strips);
    target.junctions.append(&mut source.junctions);
}
