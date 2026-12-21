#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

use std::{
    cmp::Ordering,
    collections::{BinaryHeap, HashMap, HashSet, VecDeque},
};

use crate::{
    Adjacency, ISLAND_WORLD_METRES, Mesh, Vec2, Vec3, noise,
    rng::Rng,
    terrain::{
        ProjectedFaceAreas, SurfaceMaterial, VertexFaceAdjacency, bedrock_erosion_rate,
        projected_vertex_control_areas,
    },
};

mod bank_apron;
mod carving;
mod channel;
mod contact;
mod contact_banks;
#[cfg(test)]
mod contact_tests;
mod drainage;
#[cfg(test)]
mod drainage_tests;
mod finishing;
mod geometry;
mod lake_routes;
mod lake_shore;
mod lakes;
mod rocks;
mod surface;
mod tracing;
mod waterfalls;

use carving::{
    DeltaScratch, RiverCarveOptions, RiverCarveParameters, RiverCarveScratch,
    RiverChannelParameters, RiverProfileEnvironment, RiverProfileScratch, RiverTerrain,
    WaterfallRelocation, WaterfallSiteEnvironment, average_edge_length,
    carve_submerged_river_mouth, create_delta, enforce_gentle_river_profile, form_river_profile,
    lower_profile_reach_through_confluence, relocate_conflicting_waterfalls,
    river_mouth_transition, river_ocean_entry, shape_and_carve_river, unfitted_river_depth,
};
#[cfg(test)]
use channel::duplicate_river_topology;
use channel::encode_bank_distance_in_uv;
pub(crate) use channel::encode_bank_distance_preserving;
use channel::{
    ConfluenceCarveTarget, apply_averaged, build_river_footprint, carve_confluence_connectors,
    carve_river_corridor, is_river_bed_triangle, is_river_boundary, lower_river_surroundings,
    mark_river_boundary, record_confluence_carve_target, river_half_width, river_topology_masks,
    shape_channel_ring_vertices, smooth_river_corridor, target_cross_sections,
    update_achieved_cross_sections,
};
use geometry::{
    BuiltRiverGeometry, RiverChannelFootprintOwner, RiverFootprint, RiverGeometryBuilder,
    RiverMeshBuffers, RiverOwnerKey, confluence_connector, finalize_river_budgets,
    lower_precarve_river_corridors_to_profiles, lower_precarve_river_valleys,
    raise_precarve_waterfall_shoulders, river_reaches_ocean, transfer_tributary_budgets,
};
use lake_shore::{LakeShorePin, ShoreConstraints};
pub(crate) use lakes::LakeWater;
pub(crate) use rocks::{
    append_settled_rocks, density_acceptance as rock_density_acceptance, generate_river_rock_mesh,
    sample_rock_size,
};
pub(crate) use surface::clip_above_sea as clip_river_above_sea;
use tracing::{RouteState, WaterfallClearanceIndex, update_join_flows};
#[cfg(test)]
use tracing::{calculate_flow_and_catchment, find_sources, trace_rivers};
pub(crate) use tracing::{fix_coastal_inland_seas, fix_inland_seas};
pub(crate) use waterfalls::WaterfallFoot;
use waterfalls::{
    WaterfallPatch, WaterfallPinEnvironment, WaterfallTerrainConstraints, derive_waterfall_patches,
    detect_failed_final_waterfalls, enforce_final_waterfall_edge_relationships,
    enforce_waterfall_downstream_ceiling, expand_vertex_mask_through_river_to_banks,
    pin_waterfalls_to_terrain, rebuild_final_waterfall_support_mask, recess_waterfall_notches,
    repair_collapsed_waterfall_banks, smooth_final_waterfall_patches,
    smooth_pinned_waterfall_terrain, smoothstep, squish_waterfall_downstream_spikes,
};

#[cfg(test)]
mod source_tests;
#[cfg(test)]
mod tests;

pub(crate) struct RiverParts {
    pub(crate) rivers: Vec<River>,
    pub(crate) lake_water: LakeWater,
    pub(crate) river_bed: Vec<bool>,
    pub(crate) water_bed: Vec<bool>,
    pub(crate) river_coverage: Vec<u8>,
    pub(crate) waterfall_feet: Vec<WaterfallFoot>,
    pub(crate) failed_waterfalls: Vec<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WaterfallPlacement {
    Disabled,
    Enabled,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct RiverShapeOptions {
    pub(crate) smooth: bool,
    pub(crate) form_deltas: bool,
    pub(crate) waterfall_placement: WaterfallPlacement,
    pub(crate) channel_settings: RiverChannelSettings,
}

pub(crate) const RIVER_SURFACE_OFFSET: f32 = 0.000_01;
// Unity scales the normalized terrain mesh to 2,000 metres across.
const SEA_PLANE_CLEARANCE: f32 = 0.10 / 2_000.0;
const SQUARE_METRES_PER_HECTARE: f32 = 10_000.0;
const MAX_RIVER_RINGS: u8 = 3;
const CHANNEL_FOOTPRINT_RINGS: u8 = 1;
const RIVER_BOUNDARY: u8 = 1 << 7;
const CHANNEL_RING_SHAPING_PASSES: usize = 2;
const MAXIMUM_RING_MOVE_FRACTION: f32 = 0.8;
const MAXIMUM_WIDTH_DEPTH_COMPENSATION: f32 = 0.5;
const MAXIMUM_GENTLE_RIVER_GRADE: f32 = 0.04;
const RIVER_CORRIDOR_SMOOTHING: f32 = 0.35;
// Establish a shallow valley on the original terrain before the river corridor
// is moved, tessellated, or carved.
const PRECARVE_VALLEY_OUTER_RINGS: u8 = 3;
const PRECARVE_VALLEY_CENTRE_DEPTH: f32 = 1.25 / ISLAND_WORLD_METRES;
const PRECARVE_CONFLUENCE_CONNECTOR_RINGS: u8 = MAX_RIVER_RINGS * 2 + 1;
const PRECARVE_WATERFALL_BANK_RINGS: u8 = 2;
const PRECARVE_WATERFALL_OUTER_RINGS: u8 = 3;
const RIVER_VALLEY_APRON_RINGS: u8 = 3;
const RIVER_VALLEY_BANK_DEPTH_FRACTION: f32 = 0.25;
const RIVER_REFINEMENT_PASSES: usize = 3;
const RIVER_REFINEMENT_APRON_RINGS: u8 = 2;
const MINIMUM_RIVER_EDGE_LENGTH: f32 = 1.5 / ISLAND_WORLD_METRES;
const MAXIMUM_RIVER_EDGE_LENGTH: f32 = 5.0 / ISLAND_WORLD_METRES;
const RIVER_BANK_BLEND_HALF_WIDTH_MULTIPLIER: f32 = 2.0;
const MINIMUM_RIVER_BANK_BLEND_WIDTH: f32 = 4.0 / ISLAND_WORLD_METRES;
const MAXIMUM_RIVER_BANK_BLEND_WIDTH: f32 = 20.0 / ISLAND_WORLD_METRES;
const RIVER_CHANNEL_CORE_BLEND: f32 = 0.5;
const RIVER_CHANNEL_CLEARANCE_SMOOTHING: f32 = 0.35;
const FINAL_RIVER_RELAXATION_PASSES: usize = 4;
const FINAL_RIVER_RELAXATION: f32 = 0.35;
const FINAL_RIVER_PROFILE_ATTRACTION: f32 = 0.65;
#[cfg(test)]
const WATERFALL_LIP_SMOOTHING: f32 = 0.5;
const WATERFALL_REFINEMENT_PASSES: usize = 1;
const WATERFALL_TARGET_EDGE_LENGTH: f32 = 1.25 / ISLAND_WORLD_METRES;
const WATERFALL_FINAL_SMOOTHING_PASSES: usize = 2;
const WATERFALL_EDGE_SMOOTHING_PASSES: usize = 6;
const WATERFALL_EDGE_SMOOTHING: f32 = 0.5;
const WATERFALL_EDGE_BLEND_RUN: f32 = 2.0 * WATERFALL_TARGET_EDGE_LENGTH;
const WATERFALL_SUPPORT_RUN: f32 = 0.75 / ISLAND_WORLD_METRES;
const WATERFALL_APRON_WIDTH_MULTIPLIER: f32 = 1.75;
const WATERFALL_LANDING_LENGTH_MULTIPLIER: f32 = 1.5;
// Keep legacy gradient-driven waterfall proportions independent of island height.
const WATERFALL_REFERENCE_ISLAND_HEIGHT: f32 = 200.0 / ISLAND_WORLD_METRES;
const WATERFALL_WATER_CLEARANCE: f32 = 0.03 / ISLAND_WORLD_METRES;
const WATERFALL_DOWNSTREAM_SPIKE_PASSES: usize = 4;
const WATERFALL_DOWNSTREAM_SPIKE_ALLOWANCE: f32 = 0.10 / ISLAND_WORLD_METRES;
const WATERFALL_SITE_MINIMUM_BANK_SPAN_FRACTION: f32 = 0.15;
const WATERFALL_SITE_BYPASS_MAX_HOPS: u8 = 4;
const WATERFALL_FINAL_BANK_DROP_FRACTION: f32 = 0.45;
const WATERFALL_FINAL_BANK_EDGE_DROP_FRACTION: f32 = 0.35;
// Diagnostic switch: show every completed waterfall so pre-carve shoulder
// geometry can be evaluated without whole-island rejection retries.
const ENABLE_FINAL_WATERFALL_REJECTION: bool = false;
// Diagnostic switch: retain the plunge-pool implementation while preventing
// generated waterfalls from creating pools.
const ENABLE_WATERFALL_PLUNGE_POOLS: bool = false;
const WATERFALL_POOL_MINIMUM_DROP: f32 = 0.75 / ISLAND_WORLD_METRES;
const WATERFALL_POOL_MAXIMUM_DEPTH: f32 = 0.75 / ISLAND_WORLD_METRES;
const RIVER_CHANNEL_DRAINAGE_FLOOR: f32 = 0.30;
const RIVER_VALLEY_DRAINAGE_FLOOR: f32 = 0.15;
// A strict one-ring extremum must stand this far from its neighbours relative
// to their mean horizontal spacing before the final repair touches it.
const SHARP_POINT_HEIGHT_RATIO: f32 = 0.35;
const SHARP_POINT_SMOOTHING: f32 = 0.6;
const SHARP_POINT_SMOOTHING_PASSES: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RiverSourceRule {
    catchment_square_metres: f32,
    steep_catchment_multiplier: f32,
    elevation_boost: f32,
    inverse_maximum_elevation: f32,
}

impl RiverSourceRule {
    pub(crate) const fn new(
        catchment_hectares: f32,
        steep_catchment_multiplier: f32,
        elevation_boost: f32,
        maximum_elevation: f32,
    ) -> Self {
        Self {
            catchment_square_metres: catchment_hectares * SQUARE_METRES_PER_HECTARE,
            steep_catchment_multiplier,
            elevation_boost,
            inverse_maximum_elevation: 1.0 / maximum_elevation,
        }
    }

    pub(crate) fn required_catchment(self, grade: f32, elevation: f32) -> f32 {
        let slope_response = grade * grade;
        let slope_multiplier = (self.steep_catchment_multiplier - 1.0).mul_add(slope_response, 1.0);
        let elevation_fraction = (elevation * self.inverse_maximum_elevation).clamp(0.0, 1.0);
        let elevation_multiplier = self.elevation_boost.mul_add(1.0 - elevation_fraction, 1.0);
        self.catchment_square_metres * slope_multiplier * elevation_multiplier
    }
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RiverNode {
    pub vertex: usize,
    pub flow: u32,
    pub surface: f32,
    pub position: Vec3,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct River {
    pub nodes: Vec<RiverNode>,
    pub join: Option<usize>,
}

impl River {
    /// The target channel half width at every node, using the same monotone
    /// flow-and-path growth rule the terrain carving pass uses.
    ///
    /// The returned widths use the same unit as the two inputs, so callers may
    /// ask in metres or in normalized island coordinates without conversion
    /// inside the rule.
    #[must_use]
    pub fn target_half_widths(&self, source_width: f32, maximum_width: f32) -> Vec<f32> {
        channel::target_half_widths(self, source_width, maximum_width)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RiverChannelSettings {
    pub(crate) source_width: f32,
    pub(crate) maximum_width: f32,
    pub(crate) source_depth: f32,
    pub(crate) maximum_depth: f32,
}

impl Default for RiverChannelSettings {
    fn default() -> Self {
        Self {
            source_width: 2.0 / ISLAND_WORLD_METRES,
            maximum_width: 14.0 / ISLAND_WORLD_METRES,
            source_depth: 0.35 / ISLAND_WORLD_METRES,
            maximum_depth: 2.0 / ISLAND_WORLD_METRES,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct RiverCrossSection {
    target_half_width: f32,
    nominal_depth: f32,
    achieved_width: f32,
    required_depth: f32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct RiverGenerationSettings {
    pub(crate) source_rule: RiverSourceRule,
    pub(crate) channel_settings: RiverChannelSettings,
}

#[derive(Clone, Copy, Debug, Default)]
struct RiverSedimentBudget {
    carried: f64,
    loose_eroded: f64,
    bedrock_eroded: f64,
    deposited: f64,
    exported: f64,
}

impl RiverSedimentBudget {
    fn record_erosion(&mut self, loose_depth: f32, bedrock_depth: f32, area: f32) {
        let loose = f64::from(loose_depth) * f64::from(area.max(0.0));
        let bedrock = f64::from(bedrock_depth) * f64::from(area.max(0.0));
        self.loose_eroded += loose;
        self.bedrock_eroded += bedrock;
        self.carried += loose + bedrock;
    }

    fn export_remaining(&mut self) {
        self.exported += self.carried;
        self.carried = 0.0;
    }

    fn absorb(&mut self, upstream: Self) {
        self.carried += upstream.carried;
        self.loose_eroded += upstream.loose_eroded;
        self.bedrock_eroded += upstream.bedrock_eroded;
        self.deposited += upstream.deposited;
        self.exported += upstream.exported;
    }

    fn is_balanced(self) -> bool {
        let source = self.loose_eroded + self.bedrock_eroded;
        let sink = self.carried + self.deposited + self.exported;
        (source - sink).abs() <= source.max(1.0) * 1.0e-6
    }
}

impl River {
    #[must_use]
    pub fn source_flow(&self) -> u32 {
        self.nodes.first().map_or(0, |node| node.flow)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct RiverNetwork {
    rivers: Vec<River>,
    join_vertices: Vec<Option<usize>>,
    waterfalls: Vec<Vec<bool>>,
    river_mesh_ends: Vec<Option<usize>>,
    max_flow: u32,
    max_height: f32,
    ocean: Vec<bool>,
    perimeter: Vec<bool>,
    cross_sections: Vec<Vec<RiverCrossSection>>,
    lakes: lakes::Lakes,
}

impl RiverNetwork {
    #[cfg(test)]
    pub(crate) fn generate(
        mesh: &mut Mesh,
        adjacency: &Adjacency,
        source_rule: RiverSourceRule,
        seed: u64,
    ) -> Self {
        let ocean = fix_inland_seas(mesh, adjacency);
        Self::generate_with_ocean(mesh, adjacency, source_rule, ocean, seed)
    }

    #[cfg(test)]
    pub(crate) fn generate_with_ocean(
        mesh: &mut Mesh,
        adjacency: &Adjacency,
        source_rule: RiverSourceRule,
        ocean: Vec<bool>,
        seed: u64,
    ) -> Self {
        Self::generate_with_ocean_avoiding(mesh, adjacency, source_rule, ocean, seed, &[])
    }

    #[cfg(test)]
    pub(crate) fn generate_with_ocean_avoiding(
        mesh: &mut Mesh,
        adjacency: &Adjacency,
        source_rule: RiverSourceRule,
        ocean: Vec<bool>,
        seed: u64,
        excluded: &[bool],
    ) -> Self {
        Self::generate_with_ocean_avoiding_sources(
            mesh,
            adjacency,
            RiverGenerationSettings {
                source_rule,
                channel_settings: RiverChannelSettings::default(),
            },
            ocean,
            seed,
            excluded,
            &[],
        )
    }

    pub(crate) fn generate_with_ocean_avoiding_sources(
        mesh: &Mesh,
        adjacency: &Adjacency,
        settings: RiverGenerationSettings,
        ocean: Vec<bool>,
        seed: u64,
        excluded: &[bool],
        inherited_sources: &[Vec2],
    ) -> Self {
        Self::generate_with_lake_terrain(
            mesh,
            adjacency,
            settings,
            ocean,
            seed,
            excluded,
            inherited_sources,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn generate_with_lake_terrain(
        mesh: &Mesh,
        adjacency: &Adjacency,
        settings: RiverGenerationSettings,
        ocean: Vec<bool>,
        seed: u64,
        excluded: &[bool],
        inherited_sources: &[Vec2],
        lake_terrain: Option<(&Mesh, &[bool])>,
    ) -> Self {
        debug_assert_eq!(ocean.len(), mesh.vertices.len());
        let perimeter = mesh.perimeter_mask();
        let contact::ResolvedContacts {
            drainage,
            flow,
            catchment: catchment_areas,
            sources,
        } = contact::resolve(
            mesh,
            adjacency,
            settings,
            &ocean,
            excluded,
            inherited_sources,
            seed,
        );
        let (mut rivers, mut join_vertices) =
            tracing::trace_drainage(mesh, &drainage, &flow, &catchment_areas, &sources, &ocean);
        let mut lakes = lakes::Lakes::default();
        if let Some((terrain, lake_excluded)) = lake_terrain {
            let proposed = lakes::detect(
                terrain,
                adjacency,
                &rivers,
                &ocean,
                excluded,
                lake_excluded,
                &perimeter,
            );
            if !proposed.lakes.is_empty()
                && let Some(connected) =
                    lake_routes::connect(terrain, adjacency, &drainage, &ocean, &proposed)
            {
                let (lake_flow, lake_catchment) =
                    tracing::calculate_flow_and_catchment(mesh, &connected.downstream);
                let candidates = tracing::find_sources(
                    mesh,
                    adjacency,
                    &connected.downstream,
                    &lake_catchment,
                    settings.source_rule,
                );
                let mut lake_sources = tracing::prioritize_inherited_sources(
                    mesh,
                    adjacency,
                    &candidates,
                    inherited_sources,
                    excluded,
                    &lake_catchment,
                );
                for lake in &proposed.lakes {
                    if !lake_sources.contains(&lake.outlet) {
                        lake_sources.push(lake.outlet);
                    }
                }
                lake_sources.sort_by(|&left, &right| {
                    lake_catchment[right].total_cmp(&lake_catchment[left])
                });
                (rivers, join_vertices) = tracing::trace_lake_drainage(
                    mesh,
                    &connected,
                    &lake_flow,
                    &lake_catchment,
                    &lake_sources,
                    &ocean,
                    &proposed,
                );
                lakes = proposed;
            }
        }
        update_join_flows(&mut rivers, &join_vertices);
        let max_flow = rivers
            .iter()
            .flat_map(|river| river.nodes.iter())
            .map(|node| node.flow)
            .max()
            .unwrap_or(1);
        let max_height = mesh
            .vertices
            .iter()
            .map(|vertex| vertex.z)
            .fold(f32::EPSILON, f32::max);
        let waterfalls = rivers
            .iter()
            .map(|river| vec![false; river.nodes.len()])
            .collect();
        let river_mesh_ends = vec![None; rivers.len()];
        let cross_sections = rivers
            .iter()
            .map(|river| vec![RiverCrossSection::default(); river.nodes.len()])
            .collect();
        Self {
            rivers,
            join_vertices,
            waterfalls,
            river_mesh_ends,
            max_flow,
            max_height,
            ocean,
            perimeter,
            cross_sections,
            lakes,
        }
    }

    pub(crate) fn source_positions(&self) -> impl Iterator<Item = Vec2> + '_ {
        self.rivers
            .iter()
            .filter_map(|river| river.nodes.first())
            .map(|node| node.position.truncate())
    }

    pub(crate) fn lake_shore_pin(
        &self,
        terrain: &Mesh,
        adjacency: &Adjacency,
        settings: RiverChannelSettings,
    ) -> Option<LakeShorePin> {
        LakeShorePin::new(terrain, adjacency, self, settings)
    }

    fn lake_level(&self, vertex: usize) -> Option<f32> {
        lake_level(&self.lakes, vertex)
    }

    fn downstream_surface(&self, river_index: usize) -> f32 {
        let river = &self.rivers[river_index];
        river
            .join
            .and_then(|join| self.rivers.get(join))
            .and_then(|receiver| {
                let join_vertex = self.join_vertices[river_index];
                receiver
                    .nodes
                    .iter()
                    .find(|node| Some(node.vertex) == join_vertex)
            })
            .map(|node| node.surface)
            .or_else(|| {
                river
                    .nodes
                    .last()
                    .and_then(|node| self.lake_level(node.vertex))
            })
            .unwrap_or(f32::NEG_INFINITY)
    }

    #[cfg(test)]
    pub(crate) fn shape(
        &mut self,
        mesh: &mut Mesh,
        adjacency: &Adjacency,
        material: &mut SurfaceMaterial,
        smooth: bool,
        form_deltas: bool,
    ) {
        self.shape_with_settings(
            mesh,
            adjacency,
            material,
            RiverShapeOptions {
                smooth,
                form_deltas,
                waterfall_placement: WaterfallPlacement::Enabled,
                channel_settings: RiverChannelSettings::default(),
            },
        );
    }

    pub(crate) fn shape_with_settings(
        &mut self,
        mesh: &mut Mesh,
        adjacency: &Adjacency,
        material: &mut SurfaceMaterial,
        options: RiverShapeOptions,
    ) {
        self.shape_with_settings_and_waterfall_rejections(
            mesh,
            adjacency,
            material,
            options,
            &HashSet::new(),
            None,
        );
    }

    pub(crate) fn shape_with_settings_and_waterfall_rejections(
        &mut self,
        mesh: &mut Mesh,
        adjacency: &Adjacency,
        material: &mut SurfaceMaterial,
        options: RiverShapeOptions,
        rejected_waterfall_vertices: &HashSet<usize>,
        lake_shore: Option<&LakeShorePin>,
    ) {
        material.submerged_river_carves_mut();
        if self.rivers.is_empty() {
            return;
        }
        let elevations_before = mesh
            .vertices
            .iter()
            .map(|vertex| vertex.z)
            .collect::<Vec<_>>();
        let loose_volume = material.volume(mesh);
        let preserve_projection = material.is_coastal();
        self.jiggle(mesh, preserve_projection);
        if options.smooth {
            self.smooth(mesh, adjacency, preserve_projection);
        }
        let shore = lake_shore.map(|pin| pin.at_channels(mesh));
        if let Some(shore) = &shore {
            shore.apply(mesh);
        }
        material.rescale_to_volume(mesh, loose_volume);
        let bedrock_rates: Vec<f32> = material
            .hardnesses()
            .iter()
            .map(|&hardness| bedrock_erosion_rate(hardness))
            .collect();
        self.carve(
            mesh,
            adjacency,
            material,
            &bedrock_rates,
            RiverCarveOptions {
                form_deltas: options.form_deltas,
                waterfall_placement: options.waterfall_placement,
                channel_settings: options.channel_settings,
                rejected_waterfall_vertices,
            },
            shore.as_ref(),
        );
        self.refresh(mesh);
        let footprint = build_river_footprint(self, mesh, adjacency, false);
        record_submerged_river_carves(
            material,
            &elevations_before,
            &mesh.vertices,
            &footprint.coverage,
        );
    }

    pub(crate) fn into_parts_with_waterfall_failures(
        mut self,
        mesh: &mut Mesh,
        material: &mut SurfaceMaterial,
        lake_shore: Option<&LakeShorePin>,
    ) -> RiverParts {
        let mut geometry = self.build_mesh_with_mask(mesh, material, lake_shore, true);
        for (bed, lake) in geometry.river_bed.iter_mut().zip(&self.lakes.vertex_lake) {
            *bed |= lake.is_some();
        }
        mesh.calculate_normals();
        self.refresh(mesh);
        RiverParts {
            rivers: self.rivers,
            lake_water: LakeWater::new(
                self.lakes,
                geometry.lake_channels.expect("deferred water surface"),
            ),
            river_bed: geometry.river_bed,
            water_bed: geometry.water_bed,
            river_coverage: geometry.river_coverage,
            waterfall_feet: geometry.waterfall_feet,
            failed_waterfalls: geometry.failed_waterfalls,
        }
    }

    fn jiggle(&mut self, mesh: &mut Mesh, preserve_projection: bool) {
        let mut river_vertex = vec![false; mesh.vertices.len()];
        for node in self.rivers.iter().flat_map(|river| &river.nodes) {
            river_vertex[node.vertex] = true;
        }
        let original = mesh.vertices.clone();
        let mut best_height = vec![f32::INFINITY; original.len()];
        let mut best_centroid = vec![Vec3::ZERO; original.len()];
        for triangle in mesh.triangles.chunks_exact(3) {
            let centroid = (original[triangle[0] as usize]
                + original[triangle[1] as usize]
                + original[triangle[2] as usize])
                / 3.0;
            for &vertex in triangle {
                let vertex = vertex as usize;
                if river_vertex[vertex] && centroid.z < best_height[vertex] {
                    best_height[vertex] = centroid.z;
                    best_centroid[vertex] = centroid;
                }
            }
        }
        let mut accumulated = vec![Vec3::default(); original.len()];
        let mut count = vec![0_u32; original.len()];
        for river in &self.rivers {
            for node in river
                .nodes
                .iter()
                .skip(1)
                .take(river.nodes.len().saturating_sub(2))
            {
                let current = original[node.vertex];
                let lowest = best_height[node.vertex];
                if lowest.is_finite() {
                    let centroid = best_centroid[node.vertex];
                    let slope =
                        ((current.z - lowest) / self.max_height.max(f32::EPSILON)).clamp(0.0, 1.0);
                    let moved = current * (0.35 + slope * 0.35) + centroid * (0.65 - slope * 0.35);
                    accumulated[node.vertex] += moved;
                    count[node.vertex] += 1;
                }
            }
        }
        apply_averaged(
            mesh,
            &accumulated,
            &count,
            &self.perimeter,
            preserve_projection.then_some(original),
        );
    }

    fn smooth(&self, mesh: &mut Mesh, adjacency: &Adjacency, preserve_projection: bool) {
        let original = mesh.vertices.clone();
        let mut accumulated = vec![Vec3::default(); original.len()];
        let mut count = vec![0_u32; original.len()];
        for river in &self.rivers {
            for window in river.nodes.windows(3) {
                let previous = window[0].vertex;
                let center = window[1].vertex;
                let next = window[2].vertex;
                accumulated[center] +=
                    (original[previous] + original[center] + original[next]) / 3.0;
                count[center] += 1;
                for &bank in &adjacency[center] {
                    if bank == previous || bank == next {
                        continue;
                    }
                    let (sum, total) = adjacency[bank]
                        .iter()
                        .fold((original[bank], 1_u32), |(sum, total), &neighbour| {
                            (sum + original[neighbour], total + 1)
                        });
                    accumulated[bank] += sum / total as f32;
                    count[bank] += 1;
                }
            }
        }
        apply_averaged(
            mesh,
            &accumulated,
            &count,
            &self.perimeter,
            preserve_projection.then_some(original),
        );
    }

    fn carve(
        &mut self,
        mesh: &mut Mesh,
        adjacency: &Adjacency,
        material: &mut SurfaceMaterial,
        bedrock_rates: &[f32],
        options: RiverCarveOptions<'_>,
        shore: Option<&ShoreConstraints<'_>>,
    ) {
        debug_assert_eq!(material.depths().len(), mesh.vertices.len());
        debug_assert_eq!(bedrock_rates.len(), mesh.vertices.len());
        let base_width = average_edge_length(mesh, adjacency).max(0.000_25);
        let control_areas = projected_vertex_control_areas(mesh);
        self.cross_sections = if options.form_deltas {
            self.rivers.iter().map(|_| Vec::new()).collect()
        } else {
            target_cross_sections(&self.rivers, options.channel_settings)
        };
        if !self.prepare_valid_channel_profiles(mesh, adjacency, base_width, options) {
            return;
        }
        self.prepare_channel_terrain(mesh, adjacency, material, options, shore);
        let mut terrain = RiverTerrain {
            mesh,
            adjacency,
            material,
            bedrock_rates,
            control_areas: &control_areas,
            shore,
        };
        self.carve_prepared_channels(&mut terrain, options.form_deltas);
    }

    fn prepare_valid_channel_profiles(
        &mut self,
        mesh: &Mesh,
        adjacency: &Adjacency,
        base_width: f32,
        options: RiverCarveOptions<'_>,
    ) -> bool {
        let depth_multiplier = 1.0 / (self.max_flow as f32).sqrt().max(1.0);
        let waterfall_clearance = (options.waterfall_placement == WaterfallPlacement::Enabled)
            .then(|| WaterfallClearanceIndex::new(&self.rivers, mesh, self.max_flow, base_width));
        let footprint = build_river_footprint(self, mesh, adjacency, false);
        self.prepare_channel_profiles(
            mesh,
            adjacency,
            RiverChannelParameters { depth_multiplier },
            waterfall_clearance.as_ref(),
            &footprint,
            options,
        );
        !self.rivers.is_empty()
    }

    fn prepare_channel_terrain(
        &mut self,
        mesh: &mut Mesh,
        adjacency: &Adjacency,
        material: &mut SurfaceMaterial,
        options: RiverCarveOptions<'_>,
        shore: Option<&ShoreConstraints<'_>>,
    ) {
        lower_precarve_river_valleys(self, mesh, adjacency);
        raise_precarve_waterfall_shoulders(self, mesh, adjacency);
        if let Some(shore) = shore {
            shore.apply(mesh);
        }
        self.refresh_after_vertical_displacement(mesh);
        // Valley and waterfall-shoulder shaping can move the incoming and
        // receiving centrelines by different amounts. Reconcile again after
        // those displacements so the detailed corridor, connector, and water
        // topology inherit one continuous downhill profile at every join.
        self.reconcile_confluence_profiles();
        lower_precarve_river_corridors_to_profiles(self, mesh, adjacency);
        if let Some(shore) = shore {
            shore.apply(mesh);
        }
        self.refresh(mesh);
        if !options.form_deltas {
            let loose_volume = material.volume(mesh);
            self.form_channel_rings(mesh, adjacency);
            if let Some(shore) = shore {
                shore.apply(mesh);
            }
            material.rescale_to_volume(mesh, loose_volume);
            let footprint = build_river_footprint(self, mesh, adjacency, false);
            update_achieved_cross_sections(
                self,
                mesh,
                &footprint,
                options.channel_settings.maximum_depth,
            );
            self.enforce_gentle_final_profiles(mesh);
        }
    }

    fn carve_prepared_channels(&mut self, terrain: &mut RiverTerrain<'_>, form_deltas: bool) {
        let depth_multiplier = 1.0 / (self.max_flow as f32).sqrt().max(1.0);
        // Intermediate passes establish the broad valley and delta. Only the
        // detailed final pass should force the submerged mouth below sea level.
        let carve_submerged_mouths = !form_deltas;
        let mut known_surfaces = HashMap::<usize, f32>::new();
        let mut budgets = vec![RiverSedimentBudget::default(); self.rivers.len()];
        self.carve_channels(
            terrain,
            RiverChannelParameters { depth_multiplier },
            &mut known_surfaces,
            &mut budgets,
            carve_submerged_mouths,
        );
        let footprint = build_river_footprint(self, terrain.mesh, terrain.adjacency, false);
        let channel_parameters = RiverChannelParameters { depth_multiplier };
        let carve =
            carve_river_corridor(self, terrain, &footprint, channel_parameters, &mut budgets);
        lower_river_surroundings(
            self,
            terrain,
            &footprint,
            channel_parameters,
            &carve,
            &mut budgets,
        );
        smooth_river_corridor(
            self,
            terrain.mesh,
            terrain.adjacency,
            &footprint,
            channel_parameters,
            &carve,
            terrain.shore,
        );
        carve_confluence_connectors(self, terrain, &footprint, channel_parameters, &mut budgets);
        self.reconcile_carved_confluence_profiles(terrain, &known_surfaces, &mut budgets);
        if !form_deltas {
            self.enforce_gentle_final_profiles(terrain.mesh);
            if self.reconcile_and_carve_submerged_mouth_handoffs(terrain, &mut budgets) {
                let footprint = build_river_footprint(self, terrain.mesh, terrain.adjacency, false);
                let carve = carve_river_corridor(
                    self,
                    terrain,
                    &footprint,
                    channel_parameters,
                    &mut budgets,
                );
                lower_river_surroundings(
                    self,
                    terrain,
                    &footprint,
                    channel_parameters,
                    &carve,
                    &mut budgets,
                );
                smooth_river_corridor(
                    self,
                    terrain.mesh,
                    terrain.adjacency,
                    &footprint,
                    channel_parameters,
                    &carve,
                    terrain.shore,
                );
                carve_confluence_connectors(
                    self,
                    terrain,
                    &footprint,
                    channel_parameters,
                    &mut budgets,
                );
            }
        }
        transfer_tributary_budgets(&self.rivers, &mut budgets);
        if form_deltas {
            self.deposit_deltas(terrain, &mut budgets);
        }
        finalize_river_budgets(&self.rivers, &mut budgets);
    }

    /// Reapplies shared-node and confluence constraints after every river has
    /// been carved. Both operations are one-sided lowerings, so the matching
    /// bed vertices can follow the water profile without disturbing an
    /// already lower channel.
    fn reconcile_carved_confluence_profiles(
        &mut self,
        terrain: &mut RiverTerrain<'_>,
        known_surfaces: &HashMap<usize, f32>,
        budgets: &mut [RiverSedimentBudget],
    ) -> usize {
        let previous_surfaces = self
            .rivers
            .iter()
            .flat_map(|river| river.nodes.iter().map(|node| node.surface))
            .collect::<Vec<_>>();
        self.apply_known_surface_profiles(known_surfaces);
        self.reconcile_confluence_profiles();

        let mut targets = vec![None::<ConfluenceCarveTarget>; terrain.mesh.vertices.len()];
        for ((river_index, node), previous_surface) in self
            .rivers
            .iter()
            .enumerate()
            .flat_map(|(river_index, river)| {
                river.nodes.iter().map(move |node| (river_index, node))
            })
            .zip(previous_surfaces)
        {
            let lowering = previous_surface - node.surface;
            if lowering <= f32::EPSILON {
                continue;
            }
            let target = terrain.mesh.vertices[node.vertex].z - lowering;
            record_confluence_carve_target(&mut targets, node.vertex, target, river_index);
        }

        let mut lowered = 0;
        for (vertex, target) in targets.into_iter().enumerate() {
            let Some(target) = target else {
                continue;
            };
            let depth = terrain.mesh.vertices[vertex].z - target.height;
            if depth > f32::EPSILON {
                terrain.lower_vertex_exactly(vertex, depth, &mut budgets[target.river]);
                lowered += 1;
            }
        }
        lowered
    }

    fn apply_known_surface_profiles(&mut self, known_surfaces: &HashMap<usize, f32>) {
        for (river, waterfalls) in self.rivers.iter_mut().zip(&mut self.waterfalls) {
            for node_index in 0..river.nodes.len() {
                let vertex = river.nodes[node_index].vertex;
                let Some(&surface) = known_surfaces.get(&vertex) else {
                    continue;
                };
                lower_profile_reach_through_confluence(
                    &mut river.nodes,
                    waterfalls,
                    node_index,
                    surface,
                );
            }
        }
    }

    fn form_channel_rings(&self, mesh: &mut Mesh, adjacency: &Adjacency) {
        for _ in 0..CHANNEL_RING_SHAPING_PASSES {
            let footprint = build_river_footprint(self, mesh, adjacency, false);
            shape_channel_ring_vertices(self, mesh, &footprint);
        }
    }

    fn enforce_gentle_final_profiles(&mut self, mesh: &Mesh) {
        for ((river, waterfalls), sections) in self
            .rivers
            .iter()
            .zip(&mut self.waterfalls)
            .zip(&mut self.cross_sections)
        {
            enforce_gentle_river_profile(mesh, &river.nodes, waterfalls, sections);
        }
    }

    fn prepare_channel_profiles(
        &mut self,
        mesh: &Mesh,
        adjacency: &Adjacency,
        channel_parameters: RiverChannelParameters,
        waterfall_clearance: Option<&WaterfallClearanceIndex>,
        footprint: &RiverFootprint,
        options: RiverCarveOptions<'_>,
    ) {
        let mut scratch = RiverProfileScratch::default();
        // Finish each receiver, including relocated drops, before its tributaries
        // read the junction height. Join targets always have lower indices.
        for river_index in 0..self.rivers.len() {
            let environment = RiverProfileEnvironment {
                mesh,
                adjacency,
                ocean: &self.ocean,
            };
            let terminal_ocean = river_reaches_ocean(&self.rivers[river_index], &self.ocean);
            let downstream_surface = self.downstream_surface(river_index);
            let ocean_entry = form_river_profile(
                environment,
                &mut self.rivers[river_index].nodes,
                &mut self.waterfalls[river_index],
                options.waterfall_placement,
                RiverCarveParameters {
                    downstream_surface,
                    terminal_ocean,
                    max_height: self.max_height,
                    max_flow: self.max_flow,
                    depth_multiplier: channel_parameters.depth_multiplier,
                    cross_sections: &self.cross_sections[river_index],
                },
                &mut scratch.gradients,
            );
            if let Some(head) = self.rivers[river_index].nodes.first_mut()
                && let Some(level) = lake_level(&self.lakes, head.vertex)
            {
                head.surface = level;
            }
            self.reconcile_confluence_profile(river_index);
            let profile_end = ocean_entry.map_or_else(
                || self.rivers[river_index].nodes.len().saturating_sub(1),
                |ocean_entry| ocean_entry.saturating_sub(1),
            );
            let site_environment = (!options.form_deltas)
                .then_some(options.rejected_waterfall_vertices)
                .map(|rejected| WaterfallSiteEnvironment {
                    adjacency,
                    coverage: &footprint.coverage,
                    ocean: &self.ocean,
                    perimeter: &self.perimeter,
                    rejected,
                });
            if let Some(clearance) = waterfall_clearance {
                let mut relocation = WaterfallRelocation {
                    clearance,
                    patches: &mut scratch.waterfall_patches,
                    site: site_environment,
                    river: river_index,
                };
                // Optional waterfall support cannot invalidate a sea-connected
                // river. Unplaced faces retain their local drop as ordinary
                // graded water while other supported cascades remain active.
                relocate_conflicting_waterfalls(
                    mesh,
                    &mut self.rivers[river_index].nodes,
                    &mut self.waterfalls[river_index],
                    profile_end,
                    &mut relocation,
                    &self.cross_sections[river_index],
                    &mut scratch.waterfall_drops,
                );
                // Valley shaping will lower the dry centreline by this depth.
                // Leave submerged joins to the existing sea handoff.
                if !options.form_deltas
                    && self.rivers[river_index].join.is_some()
                    && downstream_surface > PRECARVE_VALLEY_CENTRE_DEPTH
                    && !self.river_hands_off_to_sea(river_index)
                {
                    relocation.finish_confluence(
                        mesh,
                        &mut self.rivers[river_index].nodes,
                        &mut self.waterfalls[river_index],
                        &self.cross_sections[river_index],
                        &scratch.waterfall_drops,
                    );
                }
            }
            self.river_mesh_ends[river_index] = ocean_entry.map(|ocean_entry| {
                river_mouth_transition(ocean_entry, &self.waterfalls[river_index]).river_mesh_end
            });
        }
    }

    fn reconcile_confluence_profiles(&mut self) {
        for river_index in 0..self.rivers.len() {
            self.reconcile_confluence_profile(river_index);
        }
    }

    fn reconcile_confluence_profile(&mut self, incoming: usize) {
        let level = self.downstream_surface(incoming);
        if !level.is_finite() {
            return;
        }
        let river = &mut self.rivers[incoming];
        let Some(terminal) = river.nodes.last_mut() else {
            return;
        };
        terminal.surface = level;
        // The downstream lake or established receiver owns the hydraulic grade.
        // A low incoming reach pools upstream to that boundary; it cannot pull
        // the trunk down or leave a second sheet beside it at another level.
        let mut ceiling = level;
        for node in river.nodes.iter_mut().rev() {
            node.surface = node.surface.max(ceiling);
            ceiling = node.surface;
        }
        for (pair, waterfall) in river.nodes.windows(2).zip(&mut self.waterfalls[incoming]) {
            *waterfall &= pair[0].surface > pair[1].surface + f32::EPSILON;
        }
    }

    fn carve_channels(
        &mut self,
        terrain: &mut RiverTerrain<'_>,
        channel_parameters: RiverChannelParameters,
        known_surfaces: &mut HashMap<usize, f32>,
        budgets: &mut [RiverSedimentBudget],
        carve_submerged_mouths: bool,
    ) {
        let mut scratch = RiverCarveScratch::new(terrain.mesh.vertices.len());
        for (river_index, budget_output) in budgets.iter_mut().enumerate() {
            let terminal_ocean = river_reaches_ocean(&self.rivers[river_index], &self.ocean);
            let downstream_surface = self.downstream_surface(river_index);
            let nodes = &mut self.rivers[river_index].nodes;
            let cross_sections = &self.cross_sections[river_index];
            let result = shape_and_carve_river(
                terrain,
                nodes,
                &mut self.waterfalls[river_index],
                &mut scratch,
                &self.ocean,
                carve_submerged_mouths,
                RiverCarveParameters {
                    downstream_surface,
                    terminal_ocean,
                    max_height: self.max_height,
                    max_flow: self.max_flow,
                    depth_multiplier: channel_parameters.depth_multiplier,
                    cross_sections,
                },
            );
            self.river_mesh_ends[river_index] = result.river_mesh_end;
            for node in nodes {
                known_surfaces.entry(node.vertex).or_insert(node.surface);
            }
            *budget_output = result.budget;
        }
    }

    /// Recomputes and carves sea handoffs after the final confluence lowering,
    /// then extends them into branches that join a submerged receiver reach.
    ///
    /// Keep a direct mouth at its actual coastline. A tributary joining an
    /// existing sea handoff inherits that contact only at its terminal node;
    /// its inland grade must not become an extension of the estuary.
    fn reconcile_and_carve_submerged_mouth_handoffs(
        &mut self,
        terrain: &mut RiverTerrain<'_>,
        budgets: &mut [RiverSedimentBudget],
    ) -> bool {
        debug_assert_eq!(budgets.len(), self.rivers.len());
        let mut changed = false;
        for (river_index, budget) in budgets.iter_mut().enumerate().take(self.rivers.len()) {
            if !self.river_hands_off_to_sea(river_index) {
                continue;
            }
            let ocean_entry = river_ocean_entry(
                &self.rivers[river_index].nodes,
                &self.ocean,
                &self.cross_sections[river_index],
            )
            .or_else(|| {
                self.rivers[river_index]
                    .join
                    .and_then(|_| self.rivers[river_index].nodes.len().checked_sub(1))
            });
            let Some(ocean_entry) = ocean_entry else {
                self.river_mesh_ends[river_index] = None;
                continue;
            };
            let mouth = river_mouth_transition(ocean_entry, &self.waterfalls[river_index]);
            changed |= self.river_mesh_ends[river_index] != Some(mouth.river_mesh_end);
            self.river_mesh_ends[river_index] = Some(mouth.river_mesh_end);
            changed |= carve_submerged_river_mouth(
                terrain,
                &mut self.rivers[river_index].nodes,
                &mut self.waterfalls[river_index],
                mouth,
                &self.cross_sections[river_index],
                budget,
            );
        }
        changed
    }

    /// Returns whether this river reaches the sea itself or joins a receiver
    /// after that receiver has already handed its submerged mouth to the sea.
    ///
    /// Rivers are stored downstream-first, so `carve_channels` has established
    /// the receiving river's final mesh end before it reaches a tributary. That
    /// lets a tributary (and, transitively, a chain of tributaries) terminate at
    /// its shared sea contact without submerging the earlier river reach.
    fn river_hands_off_to_sea(&self, river_index: usize) -> bool {
        let Some(river) = self.rivers.get(river_index) else {
            return false;
        };
        if river_reaches_ocean(river, &self.ocean) {
            return true;
        }

        let (Some(receiver_index), Some(join_vertex)) = (
            river.join,
            self.join_vertices.get(river_index).copied().flatten(),
        ) else {
            return false;
        };
        let Some(receiver_mesh_end) = self.river_mesh_ends.get(receiver_index).copied().flatten()
        else {
            return false;
        };
        self.rivers
            .get(receiver_index)
            .and_then(|receiver| {
                receiver
                    .nodes
                    .iter()
                    .position(|node| node.vertex == join_vertex)
            })
            .is_some_and(|join_node| join_node >= receiver_mesh_end)
    }

    fn deposit_deltas(&self, terrain: &mut RiverTerrain<'_>, budgets: &mut [RiverSedimentBudget]) {
        let edge_length = average_edge_length(terrain.mesh, terrain.adjacency).max(0.000_25);
        let mut scratch = DeltaScratch::new(terrain.mesh.vertices.len());
        for (river, budget) in self.rivers.iter().zip(budgets) {
            let terminal_ocean = budget.carried > 0.0 && river_reaches_ocean(river, &self.ocean);
            if terminal_ocean {
                create_delta(
                    terrain,
                    &river.nodes,
                    budget,
                    self.max_height,
                    edge_length,
                    &mut scratch,
                );
            }
        }
    }

    #[cfg(test)]
    fn build_mesh(
        &self,
        terrain: &mut Mesh,
        _adjacency: &Adjacency,
        material: &mut SurfaceMaterial,
    ) -> Mesh {
        self.build_mesh_with_mask(terrain, material, None, false)
            .river_mesh
    }

    fn build_mesh_with_mask(
        &self,
        terrain: &mut Mesh,
        material: &mut SurfaceMaterial,
        lake_shore: Option<&LakeShorePin>,
        defer_surface: bool,
    ) -> BuiltRiverGeometry {
        RiverGeometryBuilder::new(self, terrain, material).build(lake_shore, defer_surface)
    }

    fn refresh(&mut self, mesh: &Mesh) {
        for river in &mut self.rivers {
            for node in &mut river.nodes {
                node.position = mesh.vertices[node.vertex];
            }
        }
    }

    fn refresh_after_vertical_displacement(&mut self, mesh: &Mesh) {
        for river in &mut self.rivers {
            for node in &mut river.nodes {
                let position = mesh.vertices[node.vertex];
                node.surface = lake_level(&self.lakes, node.vertex)
                    .unwrap_or(node.surface + (position.z - node.position.z));
                node.position = position;
            }
        }
    }
}

fn lake_level(lakes: &lakes::Lakes, vertex: usize) -> Option<f32> {
    lakes
        .vertex_lake
        .get(vertex)
        .copied()
        .flatten()
        .map(|index| lakes.lakes[index].level)
        .or_else(|| {
            lakes
                .lakes
                .iter()
                .find(|lake| lake.outlet == vertex)
                .map(|lake| lake.level)
        })
}

fn record_submerged_river_carves(
    material: &mut SurfaceMaterial,
    elevations_before: &[f32],
    vertices_after: &[Vec3],
    river_coverage: &[u8],
) {
    debug_assert_eq!(elevations_before.len(), vertices_after.len());
    debug_assert_eq!(river_coverage.len(), vertices_after.len());
    let carve = material.submerged_river_carves_mut();
    debug_assert_eq!(carve.len(), vertices_after.len());
    carve
        .iter_mut()
        .zip(elevations_before)
        .zip(vertices_after)
        .zip(river_coverage)
        .for_each(|(((carve, &before), after), &coverage)| {
            if coverage != 0 && after.z < 0.0 && after.z < before {
                *carve = 1.0;
            }
        });
}
