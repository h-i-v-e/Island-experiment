//! Planetary terrain in radial coordinates: the base radius is sea level,
//! positive elevations point outwards and gravity is the negative unit direction.
mod bank_apron;
mod banks;
mod channels;
mod contact_banks;
mod drainage;
mod erosion;
mod feature_index;
mod graph;
mod impacts;
mod initial_noise;
mod lake_shore;
mod lakes;
pub mod moon;
mod ocean;
mod random;
mod refine;
mod river_banks;
mod river_profile;
mod river_stages;
mod river_widths;
mod sea_proximity;
mod tectonics;
mod water_mesh;

use crate::{DVec3, PlanetError, PlanetMesh, PlanetOptions, generate, noise};
pub use drainage::Drainage;
use graph::SurfaceGraph;
pub use impacts::{ImpactCrater, ImpactOptions};
pub use initial_noise::{NoiseKind, NoiseLayer};
use lake_shore::LakeShore;
pub use lakes::Lake;
use lakes::Lakes;
pub use ocean::{OceanPass, OceanStage};
pub use river_profile::Waterfall;
pub use tectonics::{TectonicOptions, TerrainSource, Volcano};
pub use water_mesh::RiverSurface;

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct TerrainOptions {
    /// Radial displacement amplitude, relative to the original sphere radius.
    pub relief: f64,
    /// Signed relative elevation offset; never recalibrates sea level.
    pub land_bias: f64,
    pub noise_layers: [NoiseLayer; 3],
    pub source: TerrainSource,
    pub tectonics: TectonicOptions,
    pub moon: moon::MoonOptions,
    pub impacts: ImpactOptions,
    pub erosion_strength: f64,
    pub hydraulic_passes: u32,
    pub thermal_passes: u32,
    /// Fill isolated seas above the original radius before final river carving.
    /// The field name is retained for saved settings compatibility.
    pub connect_seas: bool,
    /// Rainfall catchment as a fraction of the whole sphere's surface area.
    /// Admits new reaches; accepted headwaters persist through refinement.
    pub river_catchment: f64,
    /// River incision depth relative to the original sphere radius.
    pub river_depth: f64,
    pub refinement_passes: u32,
    pub smoothing_passes: u32,
    pub river_refinement_passes: u32,
    /// Angular half-width at the sea-level radius, before catchment scaling.
    pub river_width: f64,
    /// Upstream width taper, zero for the original catchment-only widths.
    pub river_taper: f64,
}

impl Default for TerrainOptions {
    fn default() -> Self {
        Self {
            relief: 0.16,
            land_bias: 0.0,
            noise_layers: NoiseLayer::classic(),
            source: TerrainSource::Tectonics,
            tectonics: TectonicOptions::default(),
            moon: moon::MoonOptions::default(),
            impacts: ImpactOptions::default(),
            erosion_strength: 1.0,
            hydraulic_passes: 1,
            thermal_passes: 8,
            connect_seas: true,
            river_catchment: 0.0015,
            river_depth: 0.0015,
            refinement_passes: 5,
            smoothing_passes: 3,
            river_refinement_passes: 3,
            river_width: 0.003,
            river_taper: 1.0,
        }
    }
}

impl TerrainOptions {
    /// # Errors
    /// Rejects nonfinite/unbounded inputs and displacement through the centre.
    pub fn validate(&self) -> Result<(), PlanetError> {
        self.moon.validate()?;
        if self.source == TerrainSource::Moon {
            return Ok(());
        }
        self.tectonics.validate()?;
        self.impacts.validate()?;
        if self.refinement_passes > 6
            || self.river_refinement_passes > 3
            || self.smoothing_passes > 12
            || !self.river_width.is_finite()
            || !(0.0001..=0.03).contains(&self.river_width)
            || !self.river_taper.is_finite()
            || !(0.0..=1.0).contains(&self.river_taper)
        {
            return Err(PlanetError::InvalidOptions(
                "global refinement passes must be 0..6, river refinement 0..3, smoothing 0..12, river width 0.0001..0.03 and taper 0..1",
            ));
        }
        if !self.relief.is_finite()
            || !self.land_bias.is_finite()
            || self.relief < 0.0
            || self.relief + self.land_bias.abs() > 0.45
        {
            return Err(PlanetError::InvalidOptions(
                "relief plus absolute land bias must be finite and at most 0.45 radii",
            ));
        }
        for layer in self.noise_layers {
            if !layer.frequency.is_finite() || !(0.01..=100.0).contains(&layer.frequency) {
                return Err(PlanetError::InvalidOptions(
                    "noise frequencies must be between 0.01 and 100",
                ));
            }
            if !layer.weight.is_finite() || !(0.0..=2.0).contains(&layer.weight) {
                return Err(PlanetError::InvalidOptions(
                    "noise height weights must be between 0 and 2",
                ));
            }
        }
        if !self.erosion_strength.is_finite()
            || !(0.0..=8.0).contains(&self.erosion_strength)
            || self.hydraulic_passes > 128
            || self.thermal_passes > 128
        {
            return Err(PlanetError::InvalidOptions(
                "erosion strength must be 0..8 and pass counts at most 128",
            ));
        }
        if !self.river_catchment.is_finite()
            || !(1.0e-6..=1.0).contains(&self.river_catchment)
            || !self.river_depth.is_finite()
            || !(0.0..=0.02).contains(&self.river_depth)
        {
            return Err(PlanetError::InvalidOptions(
                "invalid river catchment fraction or incision depth",
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RiverSegment {
    pub from: usize,
    pub to: usize,
    pub catchment: f64,
}

#[derive(Debug, PartialEq)]
pub struct PlanetTerrain {
    pub topology: PlanetMesh,
    /// Signed radial elevation / original radius. Sea level is always zero.
    pub elevations: Vec<f64>,
    /// Linear albedo for a dry lunar body; empty for the terrestrial recipe.
    pub lunar_albedo: Vec<[f32; 4]>,
    pub normals: Vec<DVec3>,
    pub bedrock_hardness: Vec<f64>,
    pub soil_depth: Vec<f64>,
    pub drainage: Drainage,
    pub rivers: Vec<RiverSegment>,
    /// Lakes filled with water up to their lowest usable spill outlet.
    pub lakes: Vec<Lake>,
    /// Area-weighted relative material removed by drainage/channel incision.
    /// This is treated as sediment exported into the water system.
    pub incised_material: f64,
    /// Height removed by the final cross-section carve, for direct A/B inspection.
    pub channel_depths: Vec<f64>,
    /// Net terrain lift at river banks/supports, kept separately from incision.
    pub bank_lifts: Vec<f64>,
    /// Area-weighted imported spill-grade support plus net final bank shaping.
    /// Hydrological fill is separate from transported excavation sediment.
    pub bank_added_material: f64,
    pub water_elevations: Vec<f64>,
    /// Original ocean proximity, frozen before the final river carve and
    /// interpolated through contact splits. Full within 2 m, zero beyond 20 m.
    pub pre_carve_sea_proximity: Vec<f64>,
    pub river_surface: RiverSurface,
    pub waterfalls: Vec<Waterfall>,
    /// Base mesh count followed by each global and channel refinement count.
    pub refinement_vertices: Vec<usize>,
    pub ocean_passes: Vec<OceanPass>,
    pub volcanoes: Vec<Volcano>,
    pub impact_craters: Vec<ImpactCrater>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TerrainStats {
    pub land_vertices: usize,
    pub submerged_vertices: usize,
    pub submerged_area_fraction: f64,
    pub river_segments: usize,
    pub minimum_elevation: f64,
    pub maximum_elevation: f64,
    pub carved_vertices: usize,
    pub maximum_channel_depth: f64,
    pub water_triangles: usize,
    pub sea_components: usize,
}

/// Terrestrial CPU pipeline: spherical topology, tectonic drift and geology,
/// hydraulic/thermal erosion, drainage, river carving, and final normals.
///
/// # Errors
/// Propagates invalid options, topology failures, and radial/drainage failures.
pub fn generate_terrain(
    planet: PlanetOptions,
    settings: TerrainOptions,
) -> Result<PlanetTerrain, PlanetError> {
    settings.validate()?;
    if settings.source == TerrainSource::Moon {
        return moon::generate_terrain(planet, settings.moon);
    }
    let mesh = generate(planet)?;
    let field = tectonics::TectonicField::new(planet.seed, settings.tectonics);
    let mut elevations = Vec::with_capacity(mesh.directions.len());
    let mut hardness = Vec::with_capacity(mesh.directions.len());
    for &point in &mesh.directions {
        let plate = field.initial_sample(point, planet.seed, &settings);
        elevations.push(settings.land_bias + settings.relief * plate.height);
        hardness.push(plate.hardness);
    }
    let mut terrain = PlanetTerrain::from_initial_fields(
        mesh,
        elevations,
        Some(hardness),
        Some(&field),
        planet.seed,
        &settings,
    )?;
    terrain.volcanoes = field.into_volcanoes();
    Ok(terrain)
}

impl PlanetTerrain {
    #[must_use]
    pub fn is_moon(&self) -> bool {
        !self.lunar_albedo.is_empty()
    }

    /// Applies the terrain pipeline to explicit relative elevations. Useful for
    /// authored worlds and reproducible drainage fixtures as well as noise.
    ///
    /// # Errors
    /// Rejects invalid settings, mismatched elevations, or invalid final terrain.
    pub fn from_elevations(
        topology: PlanetMesh,
        elevations: Vec<f64>,
        seed: u64,
        settings: TerrainOptions,
    ) -> Result<Self, PlanetError> {
        Self::from_initial_fields(topology, elevations, None, None, seed, &settings)
    }

    fn from_initial_fields(
        mut topology: PlanetMesh,
        mut elevations: Vec<f64>,
        hardness: Option<Vec<f64>>,
        tectonic_field: Option<&tectonics::TectonicField>,
        seed: u64,
        settings: &TerrainOptions,
    ) -> Result<Self, PlanetError> {
        settings.validate()?;
        if elevations.len() != topology.directions.len()
            || elevations.iter().any(|h| !h.is_finite() || h.abs() > 0.45)
        {
            return Err(PlanetError::InvalidOptions(
                "one finite relative elevation in [-0.45, 0.45] is required per vertex",
            ));
        }
        topology.validate()?;
        let mut bedrock_hardness = hardness.unwrap_or_else(|| {
            topology
                .directions
                .iter()
                .map(|&p| {
                    let sample =
                        (noise::fractal(seed ^ 0xa409_3822_299f_31d0, p * 5.0, 4) + 1.0) * 0.5;
                    sample * sample * (3.0 - 2.0 * sample)
                })
                .collect::<Vec<_>>()
        });
        let mut soil_depth = vec![0.002; elevations.len()];
        let mut formation =
            Formation::new(seed, settings, tectonic_field, topology.directions.len());
        let mut ocean_passes = Vec::new();
        formation.initialize(
            &topology,
            &mut elevations,
            &bedrock_hardness,
            &mut soil_depth,
            &mut ocean_passes,
        );
        let mut refinement_vertices = refine_stages(
            &mut topology,
            &mut elevations,
            &mut bedrock_hardness,
            &mut soil_depth,
            &mut formation,
            &mut ocean_passes,
        )?;
        refine::validate(&topology)?;
        let graph = SurfaceGraph::new(&topology);
        refine::smooth(&graph, &mut elevations, 1.min(settings.smoothing_passes));
        erosion::erode(
            &topology.directions,
            &graph,
            &mut elevations,
            &bedrock_hardness,
            &mut soil_depth,
            settings,
        );
        // Fill inland seas before freezing river profiles and carving final beds.
        ocean::fill_stage(
            &topology,
            &graph,
            &mut elevations,
            &mut soil_depth,
            settings.connect_seas,
            OceanStage::FinalTerrain,
            &mut ocean_passes,
        );
        drop(graph);
        let channels = finish_channels(
            &mut topology,
            &mut elevations,
            &mut bedrock_hardness,
            &mut soil_depth,
            settings,
            &mut refinement_vertices,
            &formation.river_sources,
        )?;
        refine::validate(&topology)?;
        let normals = normals(&topology, &elevations);
        let terrain = Self {
            topology,
            elevations,
            lunar_albedo: Vec::new(),
            normals,
            bedrock_hardness,
            soil_depth,
            drainage: channels.drainage,
            rivers: channels.rivers,
            lakes: channels.lakes,
            incised_material: channels.incised_material + formation.river_exported,
            channel_depths: channels.channel_depths,
            bank_lifts: channels.bank_lifts,
            bank_added_material: channels.bank_added_material + formation.river_conditioned,
            water_elevations: channels.water_elevations,
            pre_carve_sea_proximity: channels.pre_carve_sea_proximity,
            river_surface: channels.river_surface,
            waterfalls: channels.waterfalls,
            refinement_vertices,
            ocean_passes,
            volcanoes: Vec::new(),
            impact_craters: formation.impacts.into_craters(),
        };
        terrain.validate()?;
        Ok(terrain)
    }

    #[must_use]
    pub fn position(&self, vertex: usize) -> DVec3 {
        self.normalized_position(vertex) * self.topology.radius
    }

    /// Render-space point in units of the original sea-level radius.
    #[must_use]
    pub fn normalized_position(&self, vertex: usize) -> DVec3 {
        self.topology.directions[vertex] * (1.0 + self.elevations[vertex])
    }

    #[must_use]
    pub fn down(&self, vertex: usize) -> DVec3 {
        -self.topology.directions[vertex]
    }

    /// Sphere-area coverage estimated by clipping each triangle at its
    /// interpolated zero elevation. Independent of adaptive vertex density.
    #[must_use]
    pub fn sea_area_fraction(&self) -> f64 {
        if self.is_moon() {
            return 0.0;
        }
        let mut area = 0.0;
        for face in &self.topology.triangles {
            let heights = face.map(|i| self.elevations[i as usize]);
            if heights.iter().all(|&h| h >= 0.0) {
                continue;
            }
            let points = face.map(|i| self.topology.directions[i as usize]);
            if heights.iter().all(|&h| h < 0.0) {
                area += graph::solid_angle(points[0], points[1], points[2]);
                continue;
            }
            let mut polygon = [DVec3::ZERO; 4];
            let mut count = 0;
            for a in 0..3 {
                let b = (a + 1) % 3;
                if heights[a] < 0.0 {
                    polygon[count] = points[a];
                    count += 1;
                }
                if (heights[a] < 0.0) != (heights[b] < 0.0) {
                    let t = heights[a] / (heights[a] - heights[b]);
                    polygon[count] = points[a].lerp(points[b], t).normalize();
                    count += 1;
                }
            }
            for i in 1..count.saturating_sub(1) {
                area += graph::solid_angle(polygon[0], polygon[i], polygon[i + 1]);
            }
        }
        (area / (4.0 * std::f64::consts::PI)).clamp(0.0, 1.0)
    }

    #[must_use]
    pub fn stats(&self) -> TerrainStats {
        TerrainStats {
            land_vertices: if self.is_moon() {
                self.elevations.len()
            } else {
                self.elevations.iter().filter(|&&h| h >= 0.0).count()
            },
            submerged_vertices: if self.is_moon() {
                0
            } else {
                self.elevations.iter().filter(|&&h| h < 0.0).count()
            },
            submerged_area_fraction: self.sea_area_fraction(),
            river_segments: self.rivers.len(),
            minimum_elevation: self
                .elevations
                .iter()
                .copied()
                .fold(f64::INFINITY, f64::min),
            maximum_elevation: self
                .elevations
                .iter()
                .copied()
                .fold(f64::NEG_INFINITY, f64::max),
            carved_vertices: self.channel_depths.iter().filter(|&&d| d > 1.0e-10).count(),
            maximum_channel_depth: self.channel_depths.iter().copied().fold(0.0, f64::max),
            water_triangles: self.river_surface.triangles.len(),
            sea_components: if self.is_moon() {
                0
            } else {
                ocean::count(&SurfaceGraph::new(&self.topology), &self.elevations)
            },
        }
    }

    /// Validates radial terrain and every drainage route. Concave terrain must
    /// not be subjected to the original sphere's convex-hull predicate.
    ///
    /// # Errors
    /// Reports nonfinite data, folded faces, or a river that cannot drain to sea.
    pub fn validate(&self) -> Result<(), PlanetError> {
        let count = self.topology.directions.len();
        if [
            self.elevations.len(),
            self.normals.len(),
            self.bedrock_hardness.len(),
            self.soil_depth.len(),
            self.drainage.receivers.len(),
            self.drainage.catchment.len(),
            self.channel_depths.len(),
            self.bank_lifts.len(),
            self.water_elevations.len(),
            self.pre_carve_sea_proximity.len(),
        ]
        .iter()
        .any(|&n| n != count)
        {
            return Err(PlanetError::InvalidTopology(
                "mismatched terrain field lengths",
            ));
        }
        for i in 0..count {
            if !self.elevations[i].is_finite()
                || 1.0 + self.elevations[i] <= 0.0
                || !self.position(i).is_finite()
                || !self.normals[i].is_finite()
                || (self.normals[i].length_squared() - 1.0).abs() > 1.0e-8
                || self.normals[i].dot(self.topology.directions[i]) <= 0.0
                || !self.bedrock_hardness[i].is_finite()
                || !(0.0..=1.0).contains(&self.bedrock_hardness[i])
                || !self.soil_depth[i].is_finite()
                || self.soil_depth[i] < 0.0
                || !self.bank_lifts[i].is_finite()
                || self.bank_lifts[i] < 0.0
                || !self.pre_carve_sea_proximity[i].is_finite()
                || !(0.0..=1.0).contains(&self.pre_carve_sea_proximity[i])
            {
                return Err(PlanetError::InvalidTopology(
                    "invalid radial terrain/material data",
                ));
            }
        }
        for face in &self.topology.triangles {
            let [a, b, c] = face.map(|i| self.normalized_position(i as usize));
            if (b - a).cross(c - a).dot(a + b + c) <= 0.0 {
                return Err(PlanetError::InvalidTopology("inverted radial terrain face"));
            }
        }
        validate_drainage(self)?;
        self.river_surface
            .validate(&self.topology, &self.elevations)?;
        Ok(())
    }
}

struct FinishedChannels {
    drainage: Drainage,
    rivers: Vec<RiverSegment>,
    lakes: Vec<Lake>,
    channel_depths: Vec<f64>,
    bank_lifts: Vec<f64>,
    bank_added_material: f64,
    water_elevations: Vec<f64>,
    pre_carve_sea_proximity: Vec<f64>,
    river_surface: RiverSurface,
    waterfalls: Vec<Waterfall>,
    incised_material: f64,
}

impl FinishedChannels {
    fn disabled(mesh: &PlanetMesh, graph: &SurfaceGraph, heights: &[f64]) -> Self {
        Self {
            drainage: drainage::route(&mesh.directions, graph, heights),
            rivers: Vec::new(),
            lakes: Vec::new(),
            channel_depths: vec![0.0; heights.len()],
            bank_lifts: vec![0.0; heights.len()],
            bank_added_material: 0.0,
            water_elevations: heights.iter().map(|height| height - 0.00001).collect(),
            pre_carve_sea_proximity: sea_proximity::build(mesh, graph, heights),
            river_surface: RiverSurface::default(),
            waterfalls: Vec::new(),
            incised_material: 0.0,
        }
    }
}

// Keep the finishing stages together: their order prevents late incision from
// undoing support smoothing and the final upstream bank lifts.
#[allow(clippy::too_many_lines)]
fn finish_channels(
    topology: &mut PlanetMesh,
    elevations: &mut Vec<f64>,
    hardness: &mut Vec<f64>,
    soil_depth: &mut Vec<f64>,
    settings: &TerrainOptions,
    refinement_vertices: &mut Vec<usize>,
    inherited_sources: &[DVec3],
) -> Result<FinishedChannels, PlanetError> {
    let mut graph = SurfaceGraph::new(topology);
    if settings.river_depth == 0.0 {
        return Ok(FinishedChannels::disabled(topology, &graph, elevations));
    }
    let routing = TerrainOptions {
        river_depth: 0.0,
        ..*settings
    };
    let support_before: f64 = soil_depth
        .iter()
        .zip(&graph.areas)
        .map(|(soil, area)| soil * area)
        .sum();
    let mut drainage = drainage::route(&topology.directions, &graph, elevations);
    let natural_rivers = drainage::select_rivers(
        &topology.directions,
        &graph,
        elevations,
        &drainage,
        settings,
        inherited_sources,
    );
    let mut lakes = lakes::detect(topology, &graph, elevations, &drainage, &natural_rivers);
    if !lakes.connect(&graph, elevations, &mut drainage) {
        lakes = Lakes::default();
    }
    let (rivers, _) = drainage::repair_with_lakes(
        &topology.directions,
        &graph,
        elevations,
        soil_depth,
        &routing,
        &mut drainage,
        inherited_sources,
        &lakes,
    );
    let rivers = if drainage::connect_contacts_with_lakes(
        &topology.directions,
        &graph,
        elevations,
        settings,
        &mut drainage,
        &rivers,
        &lakes,
    ) {
        drainage::repair_with_lakes(
            &topology.directions,
            &graph,
            elevations,
            soil_depth,
            &routing,
            &mut drainage,
            inherited_sources,
            &lakes,
        )
        .0
    } else {
        rivers
    };
    let conditioned: f64 = soil_depth
        .iter()
        .zip(&graph.areas)
        .map(|(soil, area)| soil * area)
        .sum::<f64>()
        - support_before;
    let mut sources = Vec::new();
    drainage::retain_sources(&mut sources, &topology.directions, &rivers);
    let widths = river_widths::build(topology, &drainage, &rivers, settings);
    if river_banks::narrow(topology, &graph, elevations, &rivers, &widths, settings) > 0 {
        graph = SurfaceGraph::new(topology);
    }
    let profile = river_profile::with_lakes(
        topology, elevations, &drainage, &rivers, settings, &widths, &lakes,
    );
    let footprints = channels::Footprints::with_lakes(
        topology,
        &rivers,
        &profile.levels,
        settings,
        0.0,
        &widths,
        &lakes,
    )
    .with_waterfalls(&profile.waterfalls);
    drop(widths);
    // Freeze the profile/ownership while adding detail, as Island does. Do not
    // re-route or erode between tessellations: that changes the river being refined.
    drop(drainage);
    drop(rivers);
    for _ in 0..settings.river_refinement_passes {
        let mut selected = footprints.refinement_faces(topology, &graph, elevations);
        refine_lake_edges(topology, &lakes, &mut selected);
        refine::retain_surface_faces(topology, elevations, &mut selected);
        if !selected.iter().any(|&selected| selected) {
            break;
        }
        refine::subdivide(topology, elevations, hardness, soil_depth, &selected, None)?;
        graph = SurfaceGraph::new(topology);
        lakes.update_membership(&graph, elevations);
        refinement_vertices.push(topology.directions.len());
    }
    if settings.river_refinement_passes > 0 {
        for face_detail in [false, true] {
            let mut selected = footprints.waterfall_refinement_faces(topology, face_detail);
            refine::retain_surface_faces(topology, elevations, &mut selected);
            if !selected.iter().any(|&selected| selected) {
                break;
            }
            refine::subdivide(topology, elevations, hardness, soil_depth, &selected, None)?;
            graph = SurfaceGraph::new(topology);
            lakes.update_membership(&graph, elevations);
            refinement_vertices.push(topology.directions.len());
        }
    }
    // Snapshot radial heights for the original sea mask and the B comparison.
    let mut original = elevations.clone();
    let shore = (!lakes.lakes.is_empty())
        .then(|| {
            let levels: Vec<_> = (0..original.len()).map(|i| lakes.lake_level(i)).collect();
            LakeShore::new(topology, &original, &levels, |point| {
                footprints.shore_pin_weight(point)
            })
        })
        .flatten();
    let mut pre_carve_sea_proximity = sea_proximity::build(topology, &graph, &original);
    footprints.carve(topology, elevations, soil_depth);
    respect_lake_shores(&lakes, shore.as_ref(), &original, elevations, soil_depth);
    let bank_supports = footprints.bank_supports(topology, &graph);
    let mut pins = footprints.bank_pins(topology, &graph, elevations);
    if settings.connect_seas {
        // A deep inland river bed can cross zero during excavation. It is
        // still part of its above-sea river, not a new ocean opening. Freeze
        // the sea mask before carving so water does not vanish at that contour.
        pins.preserve_ocean(&original);
    }
    pins.lift(topology, &graph, &original, elevations, soil_depth);
    footprints.relax_bed(topology, &graph, elevations, soil_depth, &pins);
    respect_lake_shores(&lakes, shore.as_ref(), &original, elevations, soil_depth);
    let mut protected = footprints.hydraulic_protection(topology);
    for (i, protected) in protected.iter_mut().enumerate() {
        *protected |=
            lakes.lake_level(i).is_some() || shore.as_ref().is_some_and(|s| s.is_protected(i));
    }
    pins.smooth_outline(topology, &protected);
    graph = SurfaceGraph::new(topology);
    pins.smooth_waterfall_approach(&graph, elevations, soil_depth);
    respect_lake_shores(&lakes, shore.as_ref(), &original, elevations, soil_depth);
    // Outline smoothing and bank lifting alter geometry/saddles. Route rainfall
    // on that final terrain, then bind water to the repaired banks.
    let mut drainage = drainage::route(&topology.directions, &graph, elevations);
    if !lakes.connect(&graph, elevations, &mut drainage) {
        return Err(PlanetError::InvalidTopology(
            "refined lake spill cannot reach the sea",
        ));
    }
    let (mut rivers, _) = drainage::repair_with_lakes(
        &topology.directions,
        &graph,
        elevations,
        soil_depth,
        &routing,
        &mut drainage,
        &sources,
        &lakes,
    );
    drainage::retain_sources(&mut sources, &topology.directions, &rivers);
    // Keep the extra face tessellation local, but smooth the complete river
    // and bank apron so no smoothing boundary remains at a waterfall lip/foot.
    // Hydraulic bounds and upstream lifts preserve the existing downhill paths.
    pins.relax_river_support(&graph, &drainage, elevations, soil_depth);
    respect_lake_shores(&lakes, shore.as_ref(), &original, elevations, soil_depth);
    // Keep the hydraulic river order stable while the final wet outline and
    // bank grading settle. Waterfall shaping retains its original face run.
    let bank_stations = footprints.bank_stations(topology);
    let bank_apron = footprints.apron_outlines(topology, &graph, &pins);
    // Last height operation: follow each bank upstream and lift dips. Rebuild
    // rainfall routing with a lift-only flood, so neither drainage repair nor
    // smoothing can cut holes back into the finished banks.
    // Inclination binding and grading can expose a new dry outline. Keep
    // checking the final water field until every resulting
    // bank edge is included, retaining all preceding height constraints.
    let mut bank_edges = Vec::new();
    loop {
        let previous = bank_edges.len();
        let edges = channels::Footprints::upstream_banks(
            topology,
            &pins,
            &original,
            elevations,
            &bank_stations,
            &bank_apron,
        );
        bank_edges.extend(edges.into_iter().filter(|&(down, up)| {
            [down, up].into_iter().all(|i| {
                lakes.lake_level(i).is_none() && !shore.as_ref().is_some_and(|s| s.is_protected(i))
            })
        }));
        bank_edges.sort_unstable();
        bank_edges.dedup();
        if bank_edges.len() == previous {
            if bank_edges
                .iter()
                .any(|&(down, up)| elevations[up] < elevations[down])
            {
                return Err(PlanetError::InvalidTopology(
                    "upstream river bank dip after final water binding",
                ));
            }
            break;
        }
        (drainage, rivers) = drainage::lift_banks_with_lakes(
            &topology.directions,
            &graph,
            elevations,
            soil_depth,
            &bank_edges,
            &routing,
            &sources,
            &lakes,
        )?;
        respect_lake_shores(&lakes, shore.as_ref(), &original, elevations, soil_depth);
        drainage::retain_sources(&mut sources, &topology.directions, &rivers);
    }
    if pins
        .sea_openings
        .iter()
        .zip(elevations.iter())
        .any(|(&opening, &height)| opening && height >= 0.0)
    {
        return Err(PlanetError::InvalidTopology(
            "sea-level river opening was refilled",
        ));
    }
    let mut water_elevations = pins.into_water(topology, elevations);
    let previous_vertices = topology.directions.len();
    let contacts = contact_banks::finish_with_lakes(
        topology,
        contact_banks::Fields {
            heights: elevations,
            hardness,
            soil: soil_depth,
            original: &mut original,
            water: &mut water_elevations,
            sea_proximity: &mut pre_carve_sea_proximity,
            bank_supports: &bank_supports,
        },
        &footprints,
        &bank_edges,
        drainage,
        rivers,
        &routing,
        &mut lakes,
        shore.as_ref(),
    )?;
    if topology.directions.len() != previous_vertices {
        refinement_vertices.push(topology.directions.len());
    }
    if bank_edges
        .iter()
        .any(|&(down, up)| elevations[up] < elevations[down])
    {
        return Err(PlanetError::InvalidTopology(
            "upstream bank apron dip after final contact grading",
        ));
    }
    drainage = contacts.drainage;
    rivers = contacts.rivers;
    let shore_height = |i, target| {
        shore
            .as_ref()
            .map_or(target, |shore| shore.clamp(i, target))
    };
    bank_apron::soften(
        topology,
        elevations,
        soil_depth,
        &contacts.surface,
        bank_apron::Limits {
            water: &mut water_elevations,
            receivers: &drainage.receivers,
            upstream_banks: &bank_edges,
            shore_height: &shore_height,
        },
        |i| footprints.waterfall_protected(i),
    );
    if !lakes.lakes.is_empty() {
        for lake in &lakes.lakes {
            water_elevations[lake.outlet] = lake.level;
        }
        grade_submerged_lake_reaches(
            &lakes,
            shore.as_ref(),
            &drainage,
            &rivers,
            &water_elevations,
            elevations,
            soil_depth,
        );
    }
    graph = SurfaceGraph::new(topology);
    let channel_depths: Vec<_> = original
        .iter()
        .zip(elevations.iter())
        .map(|(before, after)| (before - after).max(0.0))
        .collect();
    let bank_lifts: Vec<_> = original
        .iter()
        .zip(elevations.iter())
        .map(|(before, after)| (after - before).max(0.0))
        .collect();
    let incised_material = channel_depths
        .iter()
        .zip(&graph.areas)
        .map(|(depth, area)| depth * area)
        .sum::<f64>();
    let bank_added_material = conditioned
        + bank_lifts
            .iter()
            .zip(&graph.areas)
            .map(|(lift, area)| lift * area)
            .sum::<f64>();
    let (river_surface, water_elevations) = if lakes.lakes.is_empty() {
        (contacts.surface, water_elevations)
    } else {
        let lake_levels: Vec<_> = (0..elevations.len()).map(|i| lakes.lake_level(i)).collect();
        water_mesh::build_with_lakes(topology, elevations, &water_elevations, &lake_levels)
    };
    Ok(FinishedChannels {
        drainage,
        rivers,
        lakes: lakes.lakes,
        channel_depths,
        bank_lifts,
        bank_added_material,
        water_elevations,
        pre_carve_sea_proximity,
        river_surface,
        waterfalls: profile.waterfalls,
        incised_material,
    })
}

fn refine_lake_edges(mesh: &PlanetMesh, lakes: &Lakes, selected: &mut [bool]) {
    if lakes.lakes.is_empty() {
        return;
    }
    for (face, refine) in mesh.triangles.iter().zip(selected) {
        let wet = face.map(|i| lakes.lake_level(i as usize).is_some());
        *refine |= wet.iter().any(|&member| member) && wet.iter().any(|&member| !member);
    }
}

fn grade_submerged_lake_reaches(
    lakes: &Lakes,
    shore: Option<&LakeShore>,
    drainage: &Drainage,
    rivers: &[RiverSegment],
    water: &[f64],
    heights: &mut [f64],
    soil: &mut [f64],
) {
    let mut channel = vec![false; heights.len()];
    let mut graded = vec![false; heights.len()];
    for river in rivers {
        channel[river.from] = true;
    }
    for &from in &drainage.order {
        if !channel[from] {
            continue;
        }
        let Some(to) = drainage.receivers[from] else {
            continue;
        };
        if !(graded[to] || lakes.level(from).is_some() || lakes.lake_level(to).is_some())
            || heights[from] > heights[to]
        {
            continue;
        }
        let downstream = lakes.lake_level(to).unwrap_or(water[to]);
        let target = heights[to].next_up();
        let pinned = shore.map_or(target, |shore| shore.clamp(from, target));
        // A shallow spill can run over a submerged rise where it meets an
        // existing lower lake. Leave a descending bed without raising dry
        // banks or moving the final water surface.
        if pinned >= target
            && downstream > heights[to]
            && water[from] + 1.0e-9 >= downstream
            && target < water[from]
        {
            soil[from] += target - heights[from];
            heights[from] = target;
            graded[from] = true;
        }
    }
}

fn respect_lake_shores(
    lakes: &Lakes,
    shore: Option<&LakeShore>,
    original: &[f64],
    heights: &mut [f64],
    soil: &mut [f64],
) {
    if lakes.lakes.is_empty() {
        return;
    }
    for (i, height) in heights.iter_mut().enumerate() {
        let target = if lakes.lake_level(i).is_some() {
            original[i]
        } else {
            shore.map_or(*height, |shore| shore.clamp(i, *height))
        };
        if target.to_bits() != height.to_bits() {
            soil[i] = (soil[i] + (target - *height)).max(0.0);
            *height = target;
        }
    }
    // A shallow inland spill can be deeper than its height above sea. Keep
    // its incised bed inland so routing cannot turn it into an ocean root.
    for lake in &lakes.lakes {
        let height = &mut heights[lake.outlet];
        let floor = 0.0_f64.next_up();
        if *height < floor {
            soil[lake.outlet] += floor - *height;
            *height = floor;
        }
    }
}

fn normals(mesh: &PlanetMesh, elevations: &[f64]) -> Vec<DVec3> {
    let mut normals = vec![DVec3::ZERO; elevations.len()];
    for face in &mesh.triangles {
        let [a, b, c] = face.map(|i| mesh.directions[i as usize] * (1.0 + elevations[i as usize]));
        let normal = (b - a).cross(c - a);
        for &i in face {
            normals[i as usize] += normal;
        }
    }
    for normal in &mut normals {
        *normal = normal.normalize();
    }
    normals
}

fn validate_drainage(terrain: &PlanetTerrain) -> Result<(), PlanetError> {
    let count = terrain.elevations.len();
    if terrain.is_moon() {
        if terrain.lunar_albedo.len() != count
            || terrain
                .lunar_albedo
                .iter()
                .flatten()
                .any(|c| !c.is_finite() || !(0.0..=1.0).contains(c))
            || !terrain.rivers.is_empty()
            || terrain.drainage.receivers.iter().any(Option::is_some)
        {
            return Err(PlanetError::InvalidTopology("lunar terrain must be dry"));
        }
        return Ok(());
    }
    let graph = SurfaceGraph::new(&terrain.topology);
    let has_sea = terrain.elevations.iter().any(|&h| h < 0.0);
    if has_sea && terrain.drainage.order.len() != count {
        return Err(PlanetError::InvalidTopology(
            "drainage order must cover the whole sphere",
        ));
    }
    let mut ranks = vec![usize::MAX; count];
    for (rank, &i) in terrain.drainage.order.iter().enumerate() {
        if i >= count || ranks[i] != usize::MAX {
            return Err(PlanetError::InvalidTopology("invalid drainage order"));
        }
        ranks[i] = rank;
    }
    // Potential filled basins may route over raw rising terrain. Only emitted
    // river corridors are physically breached and must descend actual ground.
    for i in 0..count {
        match terrain.drainage.receivers[i] {
            Some(to)
                if to < count
                    && graph.neighbours[i].contains(&to)
                    && ranks[to] < ranks[i]
                    && terrain.elevations[i] >= 0.0 => {}
            None if terrain.elevations[i] < 0.0 || !has_sea => {}
            _ => {
                return Err(PlanetError::InvalidTopology(
                    "drainage must connect adjacent vertices to submerged roots without cycles",
                ));
            }
        }
        if !terrain.drainage.catchment[i].is_finite() || terrain.drainage.catchment[i] < 0.0 {
            return Err(PlanetError::InvalidTopology("invalid rainfall catchment"));
        }
    }
    for river in &terrain.rivers {
        if river.from >= count
            || river.to >= count
            || terrain.drainage.receivers[river.from] != Some(river.to)
            || terrain.elevations[river.to] >= terrain.elevations[river.from]
            || !river.catchment.is_finite()
            || (river.catchment - terrain.drainage.catchment[river.from]).abs() > 1.0e-12
        {
            return Err(PlanetError::InvalidTopology(
                "river does not follow drainage",
            ));
        }
    }
    Ok(())
}

struct Formation<'a> {
    seed: u64,
    settings: &'a TerrainOptions,
    tectonics: Option<&'a tectonics::TectonicField>,
    impacts: impacts::ImpactField,
    river_exported: f64,
    river_conditioned: f64,
    river_sources: Vec<DVec3>,
}

impl<'a> Formation<'a> {
    fn new(
        seed: u64,
        settings: &'a TerrainOptions,
        tectonics: Option<&'a tectonics::TectonicField>,
        vertices: usize,
    ) -> Self {
        Self {
            seed,
            settings,
            tectonics,
            impacts: impacts::ImpactField::new(seed, settings.impacts, vertices),
            river_exported: 0.0,
            river_conditioned: 0.0,
            river_sources: Vec::new(),
        }
    }

    fn initialize(
        &mut self,
        topology: &PlanetMesh,
        elevations: &mut [f64],
        hardness: &[f64],
        soil: &mut [f64],
        ocean_passes: &mut Vec<OceanPass>,
    ) {
        let graph = SurfaceGraph::new(topology);
        self.impacts.add_stage(topology, elevations, 0);
        ocean::fill_stage(
            topology,
            &graph,
            elevations,
            soil,
            self.settings.connect_seas,
            OceanStage::Initial,
            ocean_passes,
        );
        erosion::erode(
            &topology.directions,
            &graph,
            elevations,
            hardness,
            soil,
            self.settings,
        );
        river_stages::carve_with_sources(
            topology,
            &graph,
            elevations,
            hardness,
            soil,
            self.settings,
            &mut self.river_sources,
        )
        .account(&mut self.river_exported, &mut self.river_conditioned);
        ocean::fill_stage(
            topology,
            &graph,
            elevations,
            soil,
            self.settings.connect_seas,
            OceanStage::InitialErosion,
            ocean_passes,
        );
    }
}

fn refine_stages(
    topology: &mut PlanetMesh,
    elevations: &mut Vec<f64>,
    bedrock_hardness: &mut Vec<f64>,
    soil_depth: &mut Vec<f64>,
    formation: &mut Formation<'_>,
    ocean_passes: &mut Vec<OceanPass>,
) -> Result<Vec<usize>, PlanetError> {
    let Formation {
        seed,
        settings,
        tectonics: tectonic_field,
        impacts,
        river_exported,
        river_conditioned,
        river_sources,
    } = formation;
    let settings = *settings;
    let seed = *seed;
    let mut refinement_vertices = vec![topology.directions.len()];
    for pass in 0..settings.refinement_passes {
        impacts.add_stage(topology, elevations, pass + 1);
        if settings.connect_seas
            && settings.impacts.enabled
            && settings.impacts.per_stage > 0
            && settings.impacts.strength > 0.0
        {
            let graph = SurfaceGraph::new(topology);
            ocean::fill_stage(
                topology,
                &graph,
                elevations,
                soil_depth,
                settings.connect_seas,
                OceanStage::Impact(pass + 1),
                ocean_passes,
            );
        }
        let mut selected = if pass < 2 {
            refine::surface_faces(topology, elevations)
        } else {
            refine::curved_faces(topology, elevations)
        };
        let mut features: Vec<_> = impacts.features().collect();
        if let Some(field) = tectonic_field {
            features.extend(field.features(seed, settings));
        }
        refine::feature_faces(topology, &features, &mut selected);
        if !selected.iter().any(|&selected| selected) {
            break;
        }
        refine::subdivide(
            topology,
            elevations,
            bedrock_hardness,
            soil_depth,
            &selected,
            (pass < 2 || tectonic_field.is_some() || settings.impacts.enabled).then_some(
                refine::Displacement {
                    seed: if tectonic_field.is_some() {
                        seed
                    } else {
                        seed.wrapping_add(u64::from(pass) + 900)
                    },
                    settings,
                    tectonics: *tectonic_field,
                    impacts: Some(impacts),
                    broad_noise: pass < 2,
                },
            ),
        )?;
        refine::relax(topology, elevations, soil_depth, settings.smoothing_passes);
        let graph = SurfaceGraph::new(topology);
        erosion::erode(
            &topology.directions,
            &graph,
            elevations,
            bedrock_hardness,
            soil_depth,
            settings,
        );
        river_stages::carve_with_sources(
            topology,
            &graph,
            elevations,
            bedrock_hardness,
            soil_depth,
            settings,
            river_sources,
        )
        .account(river_exported, river_conditioned);
        refinement_vertices.push(topology.directions.len());
        let stage = match pass {
            0 => OceanStage::Lod2,
            2 => OceanStage::Lod1,
            _ => OceanStage::Refinement(pass + 1),
        };
        ocean::fill_stage(
            topology,
            &graph,
            elevations,
            soil_depth,
            settings.connect_seas,
            stage,
            ocean_passes,
        );
    }
    Ok(refinement_vertices)
}
