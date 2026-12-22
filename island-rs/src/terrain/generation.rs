#[cfg(feature = "gpu-generation")]
use super::GpuParticleErosionScratch;
use super::coastal_strip::{CoastalStripField, CoastalStripOptions, REAR_BLEND_METRES};
use super::coastal_uplift;
use super::erosion::{projected_face_area, projected_face_area_with_vertex};
use super::forest_edge_shrubs::{self, ShrubSurface};
use super::lod::regenerate_lods;
use super::{
    Adjacency, BinaryHeap, BoundingBox, DETAIL_DISPLACEMENT_RATIO, Decorations, File,
    GenerationMethod, GeologyField, HashSet, HydraulicScratch, ISLAND_WORLD_METRES,
    IndexedParallelIterator, IslandOptions, Mesh, MeshClipper, OnceLock, Ordering,
    ParallelIterator, ParallelSliceMut, Path, Raster, Read, River, RiverChannelSettings,
    RiverNetwork, RiverShapeOptions, RiverSourceRule, Rng, SHARP_ROCK_DISPLACEMENT_RATIO,
    StageTimer, SurfaceMaps, SurfaceMaterial, TERRAIN_RENDER_FLOOR, Terrain,
    TerrainEnvironmentField, TerrainMaterialField, Vec2, Vec3, Vec4, WaterfallPlacement,
    append_settled_rocks, bake_surface_maps, bury_river_banks, erode_mesh, fix_inland_seas,
    geology, hydraulic_erode_stage, hydraulic_erode_stage_depositing_across_sea, io,
    legacy_catchment_hectares, mem, noise, sample_grid,
};
use crate::caves::{CaveNetworkOptions, CaveOptions, CaveSet, CaveWalkOptions};
use crate::ferns::{FernMeshTile, FernMeshes, FernOptions, FernSurface, generate_ferns_with_caves};
use crate::forest::{
    ForestGenerationStats, ForestMeshKind, ForestMeshes, ForestOptions, forest_floor_mask,
};
use crate::reeds::{ReedMeshTile, ReedMeshes, ReedOptions, ReedSurface, generate_reeds};
use crate::rivers::{
    LakeWater, RiverGenerationSettings, WaterBed, WaterfallFoot, encode_bank_distance_preserving,
    generate_river_rock_mesh,
};

use std::sync::atomic::{AtomicU32, Ordering as AtomicOrdering};

/// Stable codes for `CreateMotuWithProgressV1`. Zero means no phase has started.
/// The host chooses the text and the fraction of its overall load for each code.
#[repr(u32)]
enum GenerationStage {
    Landform = 1,
    Drainage = 2,
    Valleys = 3,
    Slopes = 4,
    Erosion = 5,
    SurfaceDetail = 6,
    Rivers = 7,
    Lakes = 8,
    DistantTerrain = 9,
    RiverBanks = 10,
    TerrainIndex = 11,
    Caves = 12,
    Rocks = 13,
    Reeds = 14,
    Forest = 15,
    Shrubs = 16,
    Ferns = 17,
    Materials = 18,
}

const SEA_PROXIMITY_FULL_STRENGTH_METRES: f32 = 2.0;
const SEA_PROXIMITY_ZERO_STRENGTH_METRES: f32 = 20.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Island {
    pub(super) caves: CaveSet,
    pub(super) seed: u64,
    pub(super) options: IslandOptions,
    pub(super) coastal_strip: Option<CoastalStripOptions>,
    pub(super) polar_coast: bool,
    pub(super) generation_method: GenerationMethod,
    pub(super) terrain: Terrain,
    pub(super) material: TerrainMaterialField,
    pub(super) environment: TerrainEnvironmentField,
    pub(super) coarser_lods: [Mesh; 2],
    pub(super) estuary_locks: Vec<[u32; 2]>,
    pub(super) rivers: Vec<River>,
    pub(super) harbour: Option<crate::piers::HarbourPlan>,
    pub(super) breakwater: Option<crate::piers::BreakwaterPlan>,
    pub(super) distance_to_land: Vec<f32>,
    pub(super) submerged_river_carve: Vec<f32>,
    pub(super) river_mesh: Mesh,
    pub(super) river_banks: super::river_banks::RiverBankCache,
    pub(super) river_rock_mesh: Mesh,
    pub(super) waterfall_feet: Vec<WaterfallFoot>,
    pub(super) reeds: ReedMeshes,
    pub(super) ferns: FernMeshes,
    pub(super) forest: ForestMeshes,
    pub(super) timber: super::timber::TimberCache,
    pub(super) forest_stats: ForestGenerationStats,
    pub(super) forest_options: ForestOptions,
    pub(super) decorations: OnceLock<Decorations>,
    #[cfg(feature = "surface-atlas")]
    pub(super) surface_atlases: super::surface_atlas::SurfaceAtlasCache,
}

pub(super) struct FinalRiverGeneration {
    pub(super) lod0: Mesh,
    pub(super) material: SurfaceMaterial,
    pub(super) rivers: Vec<River>,
    lake_water: Option<LakeWater>,
    pub(super) river_bed: Vec<bool>,
    pub(super) submerged_river_carve: Vec<f32>,
    river_coverage: Vec<u8>,
    pub(super) waterfall_feet: Vec<WaterfallFoot>,
}

struct SavedIslandReader<R> {
    source: R,
    version: u8,
}

impl<R: Read> SavedIslandReader<R> {
    fn new(mut source: R) -> io::Result<Self> {
        let mut magic = [0_u8; 8];
        source.read_exact(&mut magic)?;
        if &magic[..7] != b"MOTURS\0" || !matches!(magic[7], 3..=20) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid Motu Rust free-form mesh file",
            ));
        }
        Ok(Self {
            source,
            version: magic[7],
        })
    }

    fn read_options(&mut self) -> io::Result<(IslandOptions, ForestOptions)> {
        let mut options = self.read_terrain_options()?;
        self.read_river_options(&mut options)?;
        self.read_noise_options(&mut options)?;
        if self.version == 8 {
            self.discard_f32()?;
        }
        options.terrain_size = self.read_u32()?;
        let forest_options = if self.version >= 17 {
            ForestOptions {
                patch_size_metres: self.read_f32()?,
                noise_threshold: self.read_f32()?,
                noise_octaves: self.read_u8()?,
                snowline_metres: self.read_f32()?,
                prototype_count: self.read_u8()?,
                minimum_scale: self.read_f32()?,
                maximum_scale: self.read_f32()?,
                ..ForestOptions::default()
            }
        } else {
            ForestOptions::default()
        };
        Ok((options, forest_options))
    }

    fn read_generation_method(&mut self) -> io::Result<GenerationMethod> {
        if self.version < 18 {
            return Ok(GenerationMethod::Cpu);
        }
        let tag = self.read_u8()?;
        GenerationMethod::from_tag(tag).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("unknown generation method tag {tag}"),
            )
        })
    }

    fn read_terrain_options(&mut self) -> io::Result<IslandOptions> {
        let max_height = self.read_f32()?;
        let water_ratio = self.read_f32()?;
        let slope_multiplier = self.read_f32()?;
        let coastal_slope_multiplier = self.read_f32()?;
        if self.version <= 9 {
            self.discard_f32()?;
        }
        if (7..=11).contains(&self.version) {
            self.discard_f32()?;
            self.discard_f32()?;
        }

        let defaults = IslandOptions::default();
        let hydraulic_erosion_strength =
            self.read_f32_since(4, defaults.hydraulic_erosion_strength)?;
        let hydraulic_deposition_strength =
            self.read_f32_since(6, defaults.hydraulic_deposition_strength)?;
        let hydraulic_deposition_slope_degrees =
            self.read_f32_since(6, defaults.hydraulic_deposition_slope_degrees)?;
        Ok(IslandOptions {
            max_height,
            water_ratio,
            slope_multiplier,
            coastal_slope_multiplier,
            hydraulic_erosion_strength,
            hydraulic_deposition_strength,
            hydraulic_deposition_slope_degrees,
            ..defaults
        })
    }

    fn read_river_options(&mut self, options: &mut IslandOptions) -> io::Result<()> {
        if self.version >= 11 {
            let stored_catchment = self.read_f32()?;
            options.river_source_catchment_hectares = if self.version >= 14 {
                stored_catchment
            } else {
                legacy_catchment_hectares(stored_catchment, options.water_ratio)
            };
            options.river_source_steep_catchment_multiplier = self.read_f32()?;
        } else if self.version >= 5 {
            for _ in 0..5 {
                self.discard_f32()?;
            }
        }
        if self.version >= 13 {
            let stored_elevation_parameter = self.read_f32()?;
            if self.version >= 15 {
                options.river_source_elevation_boost = stored_elevation_parameter;
            }
        }
        if self.version >= 16 {
            options.river_source_width_metres = self.read_f32()?;
            options.river_maximum_width_metres = self.read_f32()?;
            options.river_source_depth_metres = self.read_f32()?;
            options.river_maximum_depth_metres = self.read_f32()?;
        }
        Ok(())
    }

    fn read_noise_options(&mut self, options: &mut IslandOptions) -> io::Result<()> {
        if self.version >= 19 {
            options.continental_noise_frequency = self.read_f32()?;
            options.continental_noise_strength = self.read_f32()?;
            options.detail_noise_frequency = self.read_f32()?;
            options.detail_noise_strength = self.read_f32()?;
        }
        if self.version >= 20 {
            options.land_mass_offset = self.read_f32()?;
        }
        Ok(())
    }

    fn read_f32_since(&mut self, version: u8, default: f32) -> io::Result<f32> {
        if self.version >= version {
            self.read_f32()
        } else {
            Ok(default)
        }
    }

    fn discard_f32(&mut self) -> io::Result<()> {
        self.read_f32().map(drop)
    }

    fn read_u64(&mut self) -> io::Result<u64> {
        let mut bytes = [0_u8; 8];
        self.source.read_exact(&mut bytes)?;
        Ok(u64::from_le_bytes(bytes))
    }

    fn read_u32(&mut self) -> io::Result<u32> {
        let mut bytes = [0_u8; 4];
        self.source.read_exact(&mut bytes)?;
        Ok(u32::from_le_bytes(bytes))
    }

    fn read_u8(&mut self) -> io::Result<u8> {
        let mut byte = [0_u8; 1];
        self.source.read_exact(&mut byte)?;
        Ok(byte[0])
    }

    fn read_f32(&mut self) -> io::Result<f32> {
        let mut bytes = [0_u8; 4];
        self.source.read_exact(&mut bytes)?;
        Ok(f32::from_le_bytes(bytes))
    }
}

pub(super) fn generate_final_rivers(
    seed: u64,
    lod0: &Mesh,
    material: &SurfaceMaterial,
    source_rule: RiverSourceRule,
    channel_settings: RiverChannelSettings,
    coastal_strip: Option<super::coastal_strip::CoastalStripField>,
    inherited_sources: &[Vec2],
) -> Result<FinalRiverGeneration, String> {
    let _timer = StageTimer::new("rivers.final");
    let mut prepared_lod0 = lod0.clone();
    let detail_adjacency = prepared_lod0.adjacency();
    let ocean = if coastal_strip.is_some() {
        crate::rivers::fix_coastal_inland_seas(&mut prepared_lod0, &detail_adjacency)
    } else {
        fix_inland_seas(&mut prepared_lod0, &detail_adjacency)
    };
    let mut prepared_material = material.clone();
    prepared_material.set_sea_proximity(sea_proximity_strengths(
        &prepared_lod0,
        &detail_adjacency,
        &ocean,
    ));
    let mut rejected_waterfall_vertices = HashSet::new();
    loop {
        let mut attempt_lod0 = prepared_lod0.clone();
        let mut attempt_material = prepared_material.clone();
        let (channel_excluded, lake_excluded) = coastal_strip
            .map(|field| field.final_water_exclusions(&attempt_lod0, &detail_adjacency))
            .unwrap_or_default();
        let mut network = RiverNetwork::generate_with_lake_terrain(
            &attempt_lod0,
            &detail_adjacency,
            RiverGenerationSettings {
                source_rule,
                channel_settings,
            },
            ocean.clone(),
            seed,
            &channel_excluded,
            inherited_sources,
            Some((lod0, &lake_excluded)),
        );
        let lake_shore = network.lake_shore_pin(lod0, &detail_adjacency, channel_settings);
        network.shape_with_settings_and_waterfall_rejections(
            &mut attempt_lod0,
            &detail_adjacency,
            &mut attempt_material,
            RiverShapeOptions {
                smooth: true,
                form_deltas: false,
                waterfall_placement: WaterfallPlacement::Enabled,
                channel_settings,
            },
            &rejected_waterfall_vertices,
            lake_shore.as_ref(),
        );
        let parts = network.into_parts_with_waterfall_failures(
            &mut attempt_lod0,
            &mut attempt_material,
            lake_shore.as_ref(),
        );
        let rejected_before = rejected_waterfall_vertices.len();
        rejected_waterfall_vertices.extend(parts.failed_waterfalls);
        if rejected_waterfall_vertices.len() == rejected_before {
            let submerged_river_carve = attempt_material
                .submerged_river_carves()
                .ok_or_else(|| {
                    "final river generation lost its submerged-river-carve field".to_owned()
                })?
                .to_vec();
            return Ok(FinalRiverGeneration {
                lod0: attempt_lod0,
                material: attempt_material,
                rivers: parts.rivers,
                lake_water: Some(parts.lake_water),
                river_bed: parts.river_bed,
                submerged_river_carve,
                river_coverage: parts.river_coverage,
                waterfall_feet: parts.waterfall_feet,
            });
        }
    }
}

fn finish_terrain(
    finished: &mut FinalRiverGeneration,
    coast: Option<CoastalStripField>,
    seabed_depth_ratio: f32,
) -> Vec<f32> {
    let FinalRiverGeneration {
        lod0,
        material,
        river_bed,
        submerged_river_carve,
        ..
    } = finished;
    if let Some(field) = coast {
        let splits = field.add_blend_support(lod0);
        material.extend_after_edge_splits(&splits);
        for split in splits {
            let [a, b] = split.edge.map(|vertex| vertex as usize);
            river_bed.push(river_bed[a] || river_bed[b]);
            submerged_river_carve.push(
                (submerged_river_carve[b] - submerged_river_carve[a])
                    .mul_add(split.interpolation, submerged_river_carve[a]),
            );
        }
    }
    optimize_finished_terrain_surface(lod0, material, river_bed);
    if let Some(field) = coast {
        // Rivers avoid the boundary collar. Blend before measuring the
        // shoreline so wave and shore queries use the resulting land mask.
        field.blend_boundary_heights(lod0);
    }
    // Seabed deepening preserves the shoreline, so keep these distances for the sea mask.
    let distance_to_land = measure_distance_to_land(lod0, coast);
    {
        let _timer = StageTimer::new("terrain.deepen_seabed");
        if coast.is_some() {
            let pinned: Vec<_> = lod0
                .vertices
                .iter()
                .map(|&p| material.is_pinned(p))
                .collect();
            for (index, vertex) in lod0.vertices.iter_mut().enumerate() {
                if !pinned[index] && vertex.z < 0.0 && distance_to_land[index].is_finite() {
                    let weight = 1.0
                        - super::coastal_strip::CoastalStripField::pin_weight(vertex.truncate());
                    vertex.z -= distance_to_land[index] * seabed_depth_ratio * weight;
                }
            }
        } else {
            deepen_seabed(lod0, &distance_to_land, seabed_depth_ratio);
        }
    }
    distance_to_land
}

fn measure_distance_to_land(lod0: &Mesh, coast: Option<CoastalStripField>) -> Vec<f32> {
    let _timer = StageTimer::new("sea_mask.distance_to_land");
    let land: Vec<_> = lod0.vertices.iter().map(|vertex| vertex.z >= 0.0).collect();
    let mut distances = graph_distances(lod0, &lod0.adjacency(), &land);
    if let Some(field) = coast {
        for (distance, &position) in distances.iter_mut().zip(&lod0.vertices) {
            if CoastalStripField::is_pinned(position) {
                *distance = field.boundary_distance_to_land(position.truncate());
            }
        }
    }
    distances
}

fn finish_lake_banks(
    finished: &mut FinalRiverGeneration,
    coast: Option<CoastalStripField>,
) -> Vec<bool> {
    let Some(lake_water) = &mut finished.lake_water else {
        return Vec::new();
    };
    if !lake_water.has_lakes() {
        return lake_water.finish_banks(&mut finished.lod0, &finished.rivers, coast.is_some(), &[]);
    }
    let protected = coast.map_or_else(
        || finished.lod0.perimeter_mask(),
        |_| {
            finished
                .lod0
                .vertices
                .iter()
                .map(|&point| {
                    CoastalStripField::is_pinned(point)
                        || (1.0 - point.y) * ISLAND_WORLD_METRES <= REAR_BLEND_METRES
                })
                .collect::<Vec<_>>()
        },
    );
    lake_water.finish_banks(
        &mut finished.lod0,
        &finished.rivers,
        coast.is_some(),
        &protected,
    )
}

fn estuary_lock_keys(mesh: &Mesh, estuary: &[bool]) -> Vec<[u32; 2]> {
    if estuary.is_empty() {
        return Vec::new();
    }
    let mut locked = vec![false; mesh.vertices.len()];
    for face in mesh.triangles.chunks_exact(3) {
        if face.iter().any(|&index| {
            estuary.get(index as usize) == Some(&true)
                && mesh.vertices[index as usize].z >= -2.0 / ISLAND_WORLD_METRES
        }) {
            for &index in face {
                locked[index as usize] = true;
            }
        }
    }
    let mut keys: Vec<_> = mesh
        .vertices
        .iter()
        .zip(locked)
        .filter(|&(_, lock)| lock)
        .map(|(point, _)| point.truncate().to_array().map(f32::to_bits))
        .collect();
    keys.sort_unstable();
    keys.dedup();
    keys
}

fn regrade_estuary_outlets(terrain: &mut Mesh, estuary: &[bool], coastal_strip: bool) -> bool {
    if !LakeWater::lower_estuary_bed(terrain, estuary) {
        return false;
    }
    // River work can open the connection to sea in the finished mesh. Only
    // replay against the original mesh if that connection exists there too.
    let ocean = LakeWater::open_ocean(terrain, &terrain.adjacency(), coastal_strip);
    ocean.iter().zip(estuary).all(|(&sea, &cut)| !cut || sea)
}

#[derive(Clone, Copy)]
enum TerrainShape {
    Island,
    CoastalStrip(CoastalStripOptions),
    PolarCoast(CoastalStripOptions),
}

fn finish_without_rivers(
    mut lod0: Mesh,
    mut material: SurfaceMaterial,
    coast: CoastalStripField,
    seabed_depth_ratio: f32,
) -> (FinalRiverGeneration, Vec<f32>) {
    let adjacency = lod0.adjacency();
    let ocean = crate::rivers::fix_coastal_inland_seas(&mut lod0, &adjacency);
    material.set_sea_proximity(sea_proximity_strengths(&lod0, &adjacency, &ocean));

    let mut finished = FinalRiverGeneration {
        river_bed: vec![false; lod0.vertices.len()],
        submerged_river_carve: vec![0.0; lod0.vertices.len()],
        lod0,
        material,
        rivers: Vec::new(),
        lake_water: None,
        river_coverage: Vec::new(),
        waterfall_feet: Vec::new(),
    };
    let distance_to_land = finish_terrain(&mut finished, Some(coast), seabed_depth_ratio);
    (finished, distance_to_land)
}

type FinishedRiverTerrain = (FinalRiverGeneration, Vec<f32>, Vec<bool>);

fn finish_with_rivers(
    lod0: Mesh,
    material: &SurfaceMaterial,
    context: GenerationContext,
    inherited_sources: &[Vec2],
) -> Result<FinishedRiverTerrain, String> {
    let mut river_terrain = lod0;
    let mut remaining_outlet_regrades = 2;
    let mut estuary_vertices = Vec::new();
    loop {
        let mut finished = generate_final_rivers(
            context.seed,
            &river_terrain,
            material,
            context.river_source_rule,
            context.options.river_channel_settings(),
            context.coastal_strip,
            inherited_sources,
        )?;
        let mut distance_to_land = finish_terrain(
            &mut finished,
            context.coastal_strip,
            context.options.seabed_depth_distance_ratio,
        );
        let restored_bed = LakeWater::lower_estuary_bed(&mut finished.lod0, &estuary_vertices);
        let estuary = finish_lake_banks(&mut finished, context.coastal_strip);
        if !estuary.is_empty() {
            // Run the ordinary river-mouth grading against the new shoreline.
            // The added coastal support vertices are regenerated on this pass.
            if remaining_outlet_regrades > 0
                && regrade_estuary_outlets(
                    &mut river_terrain,
                    &estuary,
                    context.coastal_strip.is_some(),
                )
            {
                remaining_outlet_regrades -= 1;
                estuary_vertices.resize(river_terrain.vertices.len(), false);
                for (retained, lowered) in estuary_vertices.iter_mut().zip(estuary) {
                    *retained |= lowered;
                }
                continue;
            }
            estuary_vertices.resize(finished.lod0.vertices.len(), false);
            for (retained, lowered) in estuary_vertices.iter_mut().zip(estuary) {
                *retained |= lowered;
            }
        }
        if restored_bed || !estuary_vertices.is_empty() {
            distance_to_land = measure_distance_to_land(&finished.lod0, context.coastal_strip);
            let adjacency = finished.lod0.adjacency();
            let ocean =
                LakeWater::open_ocean(&finished.lod0, &adjacency, context.coastal_strip.is_some());
            finished.material.set_sea_proximity(sea_proximity_strengths(
                &finished.lod0,
                &adjacency,
                &ocean,
            ));
        }
        return Ok((finished, distance_to_land, estuary_vertices));
    }
}

#[derive(Default)]
struct Vegetation {
    reeds: ReedMeshes,
    forest: ForestMeshes,
    forest_stats: ForestGenerationStats,
    ferns: FernMeshes,
}

#[allow(clippy::too_many_arguments)]
fn generate_vegetation(
    seed: u64,
    terrain: &Terrain,
    material: &SurfaceMaterial,
    river_bed: &[bool],
    waterfall_feet: &[WaterfallFoot],
    forced_rock: &[bool],
    river_mesh: &Mesh,
    decorations: &mut Decorations,
    caves: &CaveSet,
    coast: Option<CoastalStripField>,
    forest_options: ForestOptions,
    reed_options: ReedOptions,
    fern_options: FernOptions,
    report: impl Fn(GenerationStage),
) -> Result<Vegetation, String> {
    let coastal_plant_depths = coast.map(|coast| {
        terrain
            .mesh()
            .vertices
            .iter()
            .zip(material.depths())
            .map(|(&point, &depth)| {
                if CoastalStripField::is_rear_support(point) {
                    0.0
                } else {
                    depth * coast.soil_richness(point.truncate())
                }
            })
            .collect::<Vec<_>>()
    });
    let plant_depths = coastal_plant_depths
        .as_deref()
        .unwrap_or_else(|| material.depths());
    report(GenerationStage::Reeds);
    let reeds = generate_reeds(
        seed,
        terrain.mesh(),
        ReedSurface {
            river_bed,
            deposited_depths: plant_depths,
            sea_proximity: material.sea_proximities(),
            forced_rock,
            stones: decorations.stone_vertices(),
            waterfall_feet,
        },
        reed_options,
    )?;
    report(GenerationStage::Forest);
    let (forest, forest_stats) = crate::forest::generate_forest_with_caves(
        seed,
        terrain,
        crate::forest::ForestSurface {
            river_bed,
            stones: decorations.stone_vertices(),
            reeds: reeds.forest_exclusion_vertices(),
            deposited_depths: plant_depths,
            sea_proximity: material.sea_proximities(),
        },
        forest_options,
        caves,
    )?;
    decorations.set_tree_anchors(forest.placements().iter().map(|placement| placement.anchor));
    report(GenerationStage::Shrubs);
    decorations.bushes = forest_edge_shrubs::scatter(
        seed,
        ShrubSurface {
            terrain,
            water: river_mesh,
            forest: &forest,
            caves,
            boulders: &decorations.boulders,
        },
    );
    if coast.is_some() {
        let radius = forest_edge_shrubs::SHRUB_RADIUS_METRES / ISLAND_WORLD_METRES;
        decorations
            .bushes
            .retain(|&point| !CoastalStripField::is_rear_support(point + Vec3::Y * radius));
    }
    report(GenerationStage::Ferns);
    let ferns = generate_ferns_with_caves(
        seed,
        terrain,
        &forest,
        FernSurface {
            river_bed,
            deposited_depths: plant_depths,
            sea_proximity: material.sea_proximities(),
            forced_rock,
            stones: decorations.stone_vertices(),
            reeds: reeds.forest_exclusion_vertices(),
            snowline_metres: forest_options.snowline_metres,
        },
        fern_options,
        caves,
    )?;
    Ok(Vegetation {
        reeds,
        forest,
        forest_stats,
        ferns,
    })
}

impl Island {
    pub(crate) fn hybrid_forest(
        &self,
    ) -> Option<(
        &crate::forest::hybrid::HybridForest,
        &[crate::forest::TreePlacement],
    )> {
        self.forest
            .hybrid
            .as_ref()
            .map(|hybrid| (hybrid, self.forest.placements.as_slice()))
    }

    /// Generates an island and all derived assets.
    ///
    /// # Errors
    ///
    /// Returns an error when an option is non-finite or outside its supported
    /// range.
    pub fn generate(seed: u64, options: IslandOptions) -> Result<Self, String> {
        Self::generate_with_forest(seed, options, ForestOptions::default())
    }

    /// Generates an island with an explicit CPU or GPU implementation.
    ///
    /// # Errors
    ///
    /// Returns an error when the requested method is unavailable, an option is
    /// invalid, or the selected implementation cannot complete generation.
    pub fn generate_with_method(
        seed: u64,
        options: IslandOptions,
        method: GenerationMethod,
    ) -> Result<Self, String> {
        Self::generate_with_forest_and_method(seed, options, ForestOptions::default(), method)
    }

    /// Generates an island with explicit deterministic forest controls.
    ///
    /// Keeping the forest value separate from the historical native terrain
    /// option block lets callers tune forest coverage without changing the
    /// native terrain fields.  It is owned by the generated island and is
    /// included in the versioned save format.
    ///
    /// # Errors
    ///
    /// Returns an error when either terrain or forest options are invalid, or
    /// when final mesh data cannot satisfy the forest ownership contracts.
    pub fn generate_with_forest(
        seed: u64,
        options: IslandOptions,
        forest_options: ForestOptions,
    ) -> Result<Self, String> {
        Self::generate_with_forest_and_method(seed, options, forest_options, GenerationMethod::Cpu)
    }

    /// Generates an island with explicit forest controls and implementation.
    ///
    /// # Errors
    ///
    /// Returns an error when the requested method is unavailable, either
    /// option block is invalid, or the selected implementation cannot
    /// complete generation.
    pub fn generate_with_forest_and_method(
        seed: u64,
        options: IslandOptions,
        forest_options: ForestOptions,
        method: GenerationMethod,
    ) -> Result<Self, String> {
        Self::generate_with_forest_reeds_and_method(
            seed,
            options,
            forest_options,
            ReedOptions::default(),
            method,
        )
    }

    /// Generates an island with explicit forest and riverbank vegetation controls.
    ///
    /// # Errors
    ///
    /// Returns an error when any option block is invalid or generation fails.
    pub fn generate_with_forest_and_reeds(
        seed: u64,
        options: IslandOptions,
        forest_options: ForestOptions,
        reed_options: ReedOptions,
    ) -> Result<Self, String> {
        Self::generate_with_forest_reeds_and_method(
            seed,
            options,
            forest_options,
            reed_options,
            GenerationMethod::Cpu,
        )
    }

    /// Generates an island with explicit forest, riverbank vegetation, and
    /// tree-trunk fern controls.
    ///
    /// # Errors
    ///
    /// Returns an error when any option block is invalid or generation fails.
    pub fn generate_with_forest_reeds_and_ferns(
        seed: u64,
        options: IslandOptions,
        forest_options: ForestOptions,
        reed_options: ReedOptions,
        fern_options: FernOptions,
    ) -> Result<Self, String> {
        Self::generate_with_forest_reeds_ferns_and_method(
            seed,
            options,
            forest_options,
            reed_options,
            fern_options,
            GenerationMethod::Cpu,
        )
    }

    #[allow(clippy::too_many_lines)]
    pub(crate) fn generate_with_forest_reeds_and_method(
        seed: u64,
        options: IslandOptions,
        forest_options: ForestOptions,
        reed_options: ReedOptions,
        method: GenerationMethod,
    ) -> Result<Self, String> {
        Self::generate_with_forest_reeds_ferns_and_method(
            seed,
            options,
            forest_options,
            reed_options,
            FernOptions::default(),
            method,
        )
    }

    #[allow(clippy::too_many_lines)]
    pub(crate) fn generate_with_forest_reeds_ferns_and_method(
        seed: u64,
        options: IslandOptions,
        forest_options: ForestOptions,
        reed_options: ReedOptions,
        fern_options: FernOptions,
        method: GenerationMethod,
    ) -> Result<Self, String> {
        Self::generate_with_caves(
            seed,
            options,
            forest_options,
            reed_options,
            fern_options,
            CaveOptions::default(),
            method,
        )
    }

    /// Generates independent cave geometry against the finished surface.
    /// # Errors
    /// Returns invalid configuration, geometry or resource-budget failures.
    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    pub fn generate_with_caves(
        seed: u64,
        options: IslandOptions,
        forest_options: ForestOptions,
        reed_options: ReedOptions,
        fern_options: FernOptions,
        cave_options: CaveOptions,
        method: GenerationMethod,
    ) -> Result<Self, String> {
        Self::generate_with_cave_networks(
            seed,
            options,
            forest_options,
            reed_options,
            fern_options,
            cave_options,
            CaveNetworkOptions::default(),
            method,
        )
    }

    /// Generates bounded cave networks against the finished island surface.
    /// # Errors
    /// Returns invalid settings, geometry or resource-budget failures.
    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    pub fn generate_with_cave_networks(
        seed: u64,
        options: IslandOptions,
        forest_options: ForestOptions,
        reed_options: ReedOptions,
        fern_options: FernOptions,
        cave_options: CaveOptions,
        network_options: CaveNetworkOptions,
        method: GenerationMethod,
    ) -> Result<Self, String> {
        Self::generate_with_cave_walks(
            seed,
            options,
            forest_options,
            reed_options,
            fern_options,
            cave_options,
            network_options,
            CaveWalkOptions::default(),
            method,
        )
    }

    /// Generates probabilistically ending, volume-unioned cave networks.
    /// # Errors
    /// Returns generation, configuration or exceptional resource errors.
    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    pub fn generate_with_cave_walks(
        seed: u64,
        options: IslandOptions,
        forest_options: ForestOptions,
        reed_options: ReedOptions,
        fern_options: FernOptions,
        cave_options: CaveOptions,
        network_options: CaveNetworkOptions,
        walk_options: CaveWalkOptions,
        method: GenerationMethod,
    ) -> Result<Self, String> {
        Self::generate_with_shape(
            seed,
            options,
            None,
            forest_options,
            reed_options,
            fern_options,
            cave_options,
            network_options,
            walk_options,
            method,
            None,
        )
    }

    /// Generates a periodic coastal section with default vegetation and CPU processing.
    /// # Errors
    /// Returns invalid terrain or strip settings, or generation failures.
    pub fn generate_coastal_strip(
        seed: u64,
        options: IslandOptions,
        strip_options: super::CoastalStripOptions,
    ) -> Result<Self, String> {
        Self::generate_coastal_strip_with_cave_walks(
            seed,
            options,
            strip_options,
            ForestOptions::default(),
            ReedOptions::default(),
            FernOptions::default(),
            CaveOptions::default(),
            CaveNetworkOptions::default(),
            CaveWalkOptions::default(),
            GenerationMethod::Cpu,
        )
    }

    /// Generates one independently processable section of a periodic flat coast.
    /// Boundary positions and hardness come from one shared noise field.
    /// # Errors
    /// Returns invalid strip, terrain, vegetation, cave or generation errors.
    #[allow(clippy::too_many_arguments)]
    pub fn generate_coastal_strip_with_cave_walks(
        seed: u64,
        options: IslandOptions,
        strip_options: super::CoastalStripOptions,
        forest_options: ForestOptions,
        reed_options: ReedOptions,
        fern_options: FernOptions,
        cave_options: CaveOptions,
        network_options: CaveNetworkOptions,
        walk_options: CaveWalkOptions,
        method: GenerationMethod,
    ) -> Result<Self, String> {
        Self::generate_with_shape(
            seed,
            options,
            Some(strip_options),
            forest_options,
            reed_options,
            fern_options,
            cave_options,
            network_options,
            walk_options,
            method,
            None,
        )
    }

    pub(crate) fn generate_polar_coastal_strip(
        seed: u64,
        options: IslandOptions,
        strip: CoastalStripOptions,
        cave_options: CaveOptions,
        network_options: CaveNetworkOptions,
        walk_options: CaveWalkOptions,
        progress: Option<&AtomicU32>,
    ) -> Result<Self, String> {
        Self::generate_landform(
            seed,
            options,
            TerrainShape::PolarCoast(strip),
            ForestOptions::default(),
            ReedOptions::default(),
            FernOptions::default(),
            cave_options,
            network_options,
            walk_options,
            GenerationMethod::Cpu,
            progress,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn generate_with_shape(
        seed: u64,
        options: IslandOptions,
        strip_options: Option<super::CoastalStripOptions>,
        forest_options: ForestOptions,
        reed_options: ReedOptions,
        fern_options: FernOptions,
        cave_options: CaveOptions,
        network_options: CaveNetworkOptions,
        walk_options: CaveWalkOptions,
        method: GenerationMethod,
        progress: Option<&AtomicU32>,
    ) -> Result<Self, String> {
        Self::generate_landform(
            seed,
            options,
            strip_options.map_or(TerrainShape::Island, TerrainShape::CoastalStrip),
            forest_options,
            reed_options,
            fern_options,
            cave_options,
            network_options,
            walk_options,
            method,
            progress,
        )
    }

    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    fn generate_landform(
        seed: u64,
        options: IslandOptions,
        shape: TerrainShape,
        forest_options: ForestOptions,
        reed_options: ReedOptions,
        fern_options: FernOptions,
        cave_options: CaveOptions,
        network_options: CaveNetworkOptions,
        walk_options: CaveWalkOptions,
        method: GenerationMethod,
        progress: Option<&AtomicU32>,
    ) -> Result<Self, String> {
        let polar_coast = matches!(shape, TerrainShape::PolarCoast(_));
        let strip_options = match shape {
            TerrainShape::Island => None,
            TerrainShape::CoastalStrip(strip) | TerrainShape::PolarCoast(strip) => {
                Some(strip.validate(options)?)
            }
        };
        if strip_options.is_some() && method != GenerationMethod::Cpu {
            return Err(
                "coastal strips currently require CPU generation to preserve seam constraints"
                    .into(),
            );
        }
        // Only the phase code is shared. No generation data depends on the reader.
        let report = |stage: GenerationStage| {
            if let Some(progress) = progress {
                progress.store(stage as u32, AtomicOrdering::Relaxed);
            }
        };
        let walk_options = walk_options.validate()?;
        let network_options = network_options.validate(&cave_options)?;
        let cave_options = cave_options.validate()?;
        method.require_available()?;
        let _timer = StageTimer::new("island.generate");
        let options = options.validate()?;
        let forest_options = forest_options.validate()?;
        let reed_options = reed_options.validate()?;
        let fern_options = fern_options.validate()?;
        let mut scratch = GenerationScratch::new(method);
        scratch.coastal_strip = strip_options.map(|strip| CoastalStripField {
            seed,
            terrain: options,
            options: strip,
        });
        report(GenerationStage::Landform);
        let (base, material) = generate_base(seed, options, &mut scratch)?;
        let mut context = GenerationContext::new(seed, options);
        context.coastal_strip = scratch.coastal_strip;
        report(GenerationStage::Drainage);
        let (mut lod2, material) = generate_lod2(&base, material, context, &mut scratch)?;
        report(GenerationStage::Valleys);
        let (lod1, material) = generate_first_lod1(&lod2, material, context, &mut scratch)?;
        report(GenerationStage::Slopes);
        let (mut lod1, material) = refine_lod1_again(&lod1, material, context, &mut scratch)?;
        report(GenerationStage::Erosion);
        let (lod0, material) = generate_broad_lod0(&lod1, material, context, &mut scratch)?;
        report(GenerationStage::SurfaceDetail);
        let (lod0, material) = generate_detail_lod0(lod0, material, context, &mut scratch)?;
        let (finished, mut distance_to_land, estuary_vertices) = if polar_coast {
            let (finished, distance_to_land) = finish_without_rivers(
                lod0,
                material,
                context
                    .coastal_strip
                    .expect("polar terrain has a coastal field"),
                options.seabed_depth_distance_ratio,
            );
            (finished, distance_to_land, Vec::new())
        } else {
            report(GenerationStage::Rivers);
            finish_with_rivers(lod0, &material, context, &scratch.river_sources)?
        };
        let FinalRiverGeneration {
            mut lod0,
            mut material,
            rivers,
            lake_water,
            mut river_bed,
            mut submerged_river_carve,
            mut river_coverage,
            waterfall_feet,
        } = finished;
        let mut water_bed = WaterBed::new(lod0.vertices.len());
        let (mut river_mesh, lake_mesh, lake_shore) = lake_water.map_or_else(
            || (Mesh::default(), Mesh::default(), Vec::new()),
            |lake_water| {
                report(GenerationStage::Lakes);
                lake_water.build(&lod0, &rivers, &mut river_bed, &mut water_bed)
            },
        );
        let (wet_vertices, splits) = water_bed.split_banks(&mut lod0);
        material.extend_after_edge_splits(&splits);
        for split in splits {
            let [a, b] = split.edge.map(|vertex| vertex as usize);
            river_bed.push(true);
            // Only contacts above sea level are inserted, so each is land.
            distance_to_land.push(0.0);
            submerged_river_carve.push(
                (submerged_river_carve[b] - submerged_river_carve[a])
                    .mul_add(split.interpolation, submerged_river_carve[a]),
            );
        }
        let estuary_locks = estuary_lock_keys(&lod0, &estuary_vertices);
        report(GenerationStage::DistantTerrain);
        let lod0_index = {
            let _timer = StageTimer::new("lod.simplify");
            if let Some(field) = context.coastal_strip {
                super::lod::regenerate_coastal_lods(
                    &mut lod0,
                    &mut lod1,
                    &mut lod2,
                    field,
                    &lake_shore,
                    [&river_mesh, &lake_mesh],
                    &estuary_locks,
                )
            } else {
                regenerate_lods(
                    &mut lod0,
                    &mut lod1,
                    &mut lod2,
                    &lake_shore,
                    [&river_mesh, &lake_mesh],
                    &estuary_locks,
                )
            }
        };
        if !polar_coast {
            report(GenerationStage::RiverBanks);
            let lake_contacts: HashSet<_> = lake_mesh
                .vertices
                .iter()
                .map(|point| point.to_array().map(f32::to_bits))
                .collect();
            let shared_water =
                |point: Vec3| lake_contacts.contains(&point.to_array().map(f32::to_bits));
            bury_river_banks(&mut river_mesh, &lod0, &lod0_index, shared_water);
            river_mesh = crate::rivers::clip_river_above_sea(river_mesh);
            encode_bank_distance_preserving(&mut river_mesh, shared_water);
        }
        let lake_index =
            (!lake_mesh.triangles.is_empty()).then(|| super::TriangleIndex::new(&lake_mesh));
        report(GenerationStage::TerrainIndex);
        let mut terrain = {
            let _timer = StageTimer::new("terrain.index");
            Terrain::with_index(lod0, lod0_index)
        };
        report(GenerationStage::Caves);
        let cave_hazard = |point: Vec2| {
            (context.coastal_strip.is_some()
                && (1.0 - point.y) * ISLAND_WORLD_METRES <= REAR_BLEND_METRES)
                || lake_index.as_ref().is_some_and(|index| {
                    super::sampling::sample_mesh_triangle(&lake_mesh, index, point).is_some()
                })
                || rivers.iter().any(|river| {
                    river.nodes.windows(2).any(|pair| {
                        let a = pair[0].position.truncate();
                        let b = pair[1].position.truncate();
                        let edge = b - a;
                        let t = ((point - a).dot(edge) / edge.length_squared().max(1.0e-12))
                            .clamp(0.0, 1.0);
                        point.distance(a + edge * t)
                            < (cave_options.chamber_width + 20.0) / ISLAND_WORLD_METRES
                    })
                })
        };
        let mut caves = CaveSet::generate_wandering(
            seed,
            &terrain,
            cave_options,
            network_options,
            walk_options,
            cave_hazard,
        )?;
        if context.coastal_strip.is_none() {
            super::cave_cut::try_carve(
                seed,
                &mut terrain,
                [&mut lod1, &mut lod2],
                &mut caves,
                &cave_hazard,
            );
        }
        let forced_rock = sharp_rock_mask(terrain.mesh());
        append_lake_water(&mut river_mesh, lake_mesh);
        // River coverage is recorded before the lake cut. Place the stones on
        // the final terrain, shared by the rendered mesh and collision surface.
        report(GenerationStage::Rocks);
        let mut river_rock_mesh = if polar_coast {
            Mesh::default()
        } else {
            river_coverage.resize(terrain.vertex_count(), 0);
            generate_river_rock_mesh(seed, terrain.mesh(), &river_coverage)
        };
        let (mut decorations, mut settled_rocks) =
            Decorations::generate(seed, &terrain, strip_options.is_some(), method)?;
        settled_rocks.retain(|rock| {
            !caves.excludes(
                rock.anchor * ISLAND_WORLD_METRES,
                rock.radius * ISLAND_WORLD_METRES,
            )
        });
        decorations.boulders = append_settled_rocks(seed, &settled_rocks, &mut river_rock_mesh);
        let Vegetation {
            reeds,
            forest,
            forest_stats,
            ferns,
        } = if polar_coast {
            Vegetation::default()
        } else {
            generate_vegetation(
                seed,
                &terrain,
                &material,
                &river_bed,
                &waterfall_feet,
                &forced_rock,
                &river_mesh,
                &mut decorations,
                &caves,
                context.coastal_strip,
                forest_options,
                reed_options,
                fern_options,
                report,
            )?
        };
        report(GenerationStage::Materials);
        let mut forest_floor = if polar_coast {
            vec![false; terrain.vertex_count()]
        } else {
            forest_floor_mask(seed, terrain.mesh(), forest.placements())
        };
        for &vertex in ferns.support_vertices() {
            if let Some(value) = forest_floor.get_mut(vertex as usize) {
                *value = true;
            }
        }
        let mut environment =
            TerrainEnvironmentField::from_masks(&forest_floor, decorations.stone_vertices());
        if context.coastal_strip.is_some() {
            for (value, &position) in environment.values.iter_mut().zip(&terrain.mesh().vertices) {
                if super::coastal_strip::CoastalStripField::is_pinned(position) {
                    *value = Vec2::ZERO;
                }
            }
        }
        // Only the final submerged surface and its shared edge are fully wet.
        // Keep the wider carved footprint for vegetation and channel shaping.
        let mut material =
            TerrainMaterialField::from_surface(&material, &wet_vertices, &forced_rock);
        material.suppress_grass_at_vertices(reeds.forest_exclusion_vertices());
        material.suppress_grass_at_vertices(ferns.support_vertices());
        if let Some(field) = context.coastal_strip {
            field.apply_boundary_materials(terrain.mesh(), &mut material);
        }
        Ok(Self {
            caves,
            seed,
            options,
            coastal_strip: strip_options,
            polar_coast,
            generation_method: method,
            terrain,
            material,
            environment,
            coarser_lods: [lod1, lod2],
            estuary_locks,
            rivers,
            harbour: None,
            breakwater: None,
            distance_to_land,
            submerged_river_carve,
            river_mesh,
            river_rock_mesh,
            waterfall_feet,
            reeds,
            ferns,
            forest,
            forest_stats,
            forest_options,
            decorations: OnceLock::from(decorations),
            river_banks: super::river_banks::RiverBankCache::default(),
            timber: super::timber::TimberCache::default(),
            #[cfg(feature = "surface-atlas")]
            surface_atlases: super::surface_atlas::SurfaceAtlasCache::default(),
        })
    }

    #[must_use]
    pub const fn caves(&self) -> &CaveSet {
        &self.caves
    }

    #[must_use]
    pub const fn seed(&self) -> u64 {
        self.seed
    }

    #[must_use]
    pub const fn options(&self) -> IslandOptions {
        self.options
    }

    pub(crate) const fn is_polar_coast(&self) -> bool {
        self.polar_coast
    }

    #[must_use]
    pub const fn generation_method(&self) -> GenerationMethod {
        self.generation_method
    }

    #[must_use]
    pub const fn forest_options(&self) -> ForestOptions {
        self.forest_options
    }

    #[must_use]
    pub const fn terrain(&self) -> &Terrain {
        &self.terrain
    }

    #[must_use]
    pub fn lod(&self, level: usize) -> Option<&Mesh> {
        match level {
            0 => Some(self.terrain.mesh()),
            1 => Some(&self.coarser_lods[0]),
            2 => Some(&self.coarser_lods[1]),
            _ => None,
        }
    }

    /// Produces one unsliced LOD3 silhouette from LOD2, retaining the ocean floor cutoff.
    #[must_use]
    pub fn horizon_mesh(&self) -> Mesh {
        let mut mesh =
            super::lod::simplify_horizon_mesh(&self.coarser_lods[1], &self.estuary_locks)
                .clipped_above(TERRAIN_RENDER_FLOOR);
        // The horizon shader consumes positions only.
        mesh.normals.clear();
        mesh.uv.clear();
        mesh
    }

    /// Returns the corrected support mesh intended for display.
    #[must_use]
    pub fn render_lod(&self, level: usize) -> Option<&Mesh> {
        self.lod(level)
    }

    #[must_use]
    pub const fn river_mesh(&self) -> &Mesh {
        &self.river_mesh
    }

    #[must_use]
    pub const fn river_rock_mesh(&self) -> &Mesh {
        &self.river_rock_mesh
    }

    pub(crate) fn forest_mesh_grid(
        &self,
        kind: ForestMeshKind,
        visual_lod: usize,
        bounds: BoundingBox,
        divisions: usize,
    ) -> Option<Vec<crate::forest::ForestMeshTile>> {
        self.forest.mesh_grid(kind, visual_lod, bounds, divisions)
    }

    #[must_use]
    pub(crate) fn reed_mesh_tiles(&self) -> &[ReedMeshTile] {
        self.reeds.tiles()
    }

    pub(crate) fn reed_instances(&self) -> &ReedMeshes {
        &self.reeds
    }

    #[must_use]
    pub(crate) fn fern_mesh_tiles(&self) -> &[FernMeshTile] {
        self.ferns.tiles()
    }

    #[allow(dead_code)]
    pub(crate) fn forest_wood_mesh_grid(
        &self,
        visual_lod: usize,
        bounds: BoundingBox,
        divisions: usize,
    ) -> Option<Vec<crate::forest::ForestMeshTile>> {
        self.forest_mesh_grid(ForestMeshKind::Wood, visual_lod, bounds, divisions)
    }

    #[allow(dead_code)]
    pub(crate) fn forest_foliage_mesh_grid(
        &self,
        visual_lod: usize,
        bounds: BoundingBox,
        divisions: usize,
    ) -> Option<Vec<crate::forest::ForestMeshTile>> {
        self.forest_mesh_grid(ForestMeshKind::Foliage, visual_lod, bounds, divisions)
    }

    #[must_use]
    #[allow(dead_code)]
    pub(crate) fn forest_meshes(&self) -> &ForestMeshes {
        &self.forest
    }

    #[must_use]
    #[allow(dead_code)]
    pub(crate) fn forest_stats(&self) -> &ForestGenerationStats {
        &self.forest_stats
    }

    #[must_use]
    pub(crate) fn waterfall_feet(&self) -> &[WaterfallFoot] {
        &self.waterfall_feet
    }

    #[must_use]
    pub fn rivers(&self) -> &[River] {
        &self.rivers
    }

    #[must_use]
    /// Returns the decorations generated with this island.
    ///
    /// # Panics
    ///
    /// Panics only if the island was constructed without completing generation.
    pub fn decorations(&self) -> &Decorations {
        self.decorations
            .get()
            .expect("generated islands always contain decorations")
    }

    #[must_use]
    pub fn render(&self, width: u32, height: u32) -> Raster {
        let mut raster = Raster::new(width, height);
        raster.render(self);
        raster
    }

    #[must_use]
    pub fn height_map(&self, width: u32, height: u32) -> Vec<f32> {
        if width == 0 || height == 0 {
            return Vec::new();
        }

        let width_usize = width as usize;
        let mut output = vec![0.0; width_usize * height as usize];
        output
            .par_chunks_mut(width_usize)
            .enumerate()
            .for_each(|(y, row)| {
                let v = y as f32 / height.saturating_sub(1).max(1) as f32;
                for (x, value) in row.iter_mut().enumerate() {
                    let u = x as f32 / width.saturating_sub(1).max(1) as f32;
                    let height = self.terrain.sample_height_map(u, v);
                    *value = self.terrain.cart_track_height(Vec2::new(u, v), height);
                }
            });
        output
    }

    #[must_use]
    pub fn sea_depth_map(&self, width: u32, height: u32) -> Vec<f32> {
        sample_grid(width, height, |u, v| {
            (-self.terrain.sample(u, v) / (self.options.max_height * 0.28)).clamp(0.0, 1.0)
        })
    }

    /// Bakes a linear interleaved RGBA8 texture for coastal waves, distance to
    /// land, and wave suppression from submerged riverbeds and coastal breakwaters.
    #[must_use]
    pub fn sea_mask(&self, width: u32, height: u32) -> Option<crate::SeaMask> {
        let wave_suppression = combined_wave_suppression(
            self.terrain.mesh(),
            &self.material.values,
            &self.submerged_river_carve,
        )?;
        crate::sea_mask::bake_sea_mask(
            &self.terrain,
            &self.distance_to_land,
            &wave_suppression,
            &|point| {
                if let Some(plan) = &self.harbour {
                    plan.wave_shelter(point)
                } else {
                    self.breakwater
                        .as_ref()
                        .map_or(crate::sea_mask::WaveShelter::OPEN, |plan| {
                            plan.wave_shelter(point)
                        })
                }
            },
            width,
            height,
        )
    }

    /// Bakes high-detail normal corrections, directional terrain occlusion,
    /// and vertically projected low-poly canopy occlusion for a target LOD.
    #[must_use]
    pub fn surface_maps(&self, lod: usize, width: u32, height: u32) -> Option<SurfaceMaps> {
        let target = self.lod(lod)?;
        Some(bake_surface_maps(
            &self.terrain,
            (lod != 0).then_some(target),
            self.forest.mesh(ForestMeshKind::Foliage, 2),
            width.max(1),
            height.max(1),
        ))
    }

    #[must_use]
    pub fn normal_map(&self, width: u32, height: u32) -> Vec<u8> {
        let mut output = Vec::with_capacity(width as usize * height as usize * 3);
        for y in 0..height {
            let v = y as f32 / height.saturating_sub(1).max(1) as f32;
            for x in 0..width {
                let u = x as f32 / width.saturating_sub(1).max(1) as f32;
                let normal = self.terrain.sample_normal(u, v);
                output.extend([
                    ((normal.x * 0.5 + 0.5) * 255.0) as u8,
                    ((normal.y * 0.5 + 0.5) * 255.0) as u8,
                    ((normal.z * 0.5 + 0.5) * 255.0) as u8,
                ]);
            }
        }
        output
    }

    #[must_use]
    pub fn foliage_map(&self, dimension: u32) -> Vec<u32> {
        let mut map = vec![0_u32; dimension as usize * dimension as usize];
        if self.polar_coast {
            return map;
        }
        let put = |map: &mut [u32], points: &[Vec3], shift: u32, value: u32| {
            for point in points {
                let x = (point.x * (dimension - 1) as f32).round() as usize;
                let y = (point.y * (dimension - 1) as f32).round() as usize;
                map[y * dimension as usize + x] |= value << shift;
            }
        };
        let decorations = self.decorations();
        put(&mut map, &decorations.trees, 24, 255);
        put(&mut map, &decorations.bushes, 16, 210);
        for y in 0..dimension {
            for x in 0..dimension {
                let u = x as f32 / dimension.saturating_sub(1).max(1) as f32;
                let v = y as f32 / dimension.saturating_sub(1).max(1) as f32;
                let richness = noise::fractal(self.seed, u * 5.0, v * 5.0, 3);
                map[y as usize * dimension as usize + x as usize] |=
                    ((richness * 0.5 + 0.5) * 255.0) as u32;
            }
        }
        map
    }

    /// Saves the complete generated island as a versioned, compressed snapshot.
    ///
    /// # Errors
    ///
    /// Returns an I/O error if the destination cannot be created or written.
    pub fn save(&self, path: impl AsRef<Path>) -> io::Result<()> {
        super::snapshot::save(self, path.as_ref())
    }

    /// Restores a complete generated snapshot. Legacy seed/options files remain
    /// readable and are deterministically regenerated for compatibility.
    ///
    /// # Errors
    ///
    /// Returns an I/O error for unreadable, truncated, or invalid input.
    pub fn load(path: impl AsRef<Path>) -> io::Result<Self> {
        let path = path.as_ref();
        if super::snapshot::is_snapshot(path)? {
            return super::snapshot::load(path);
        }
        let mut reader = SavedIslandReader::new(File::open(path)?)?;
        let seed = reader.read_u64()?;
        let (options, forest_options) = reader.read_options()?;
        let method = reader.read_generation_method()?;
        Self::generate_with_forest_and_method(seed, options, forest_options, method)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }

    #[must_use]
    pub fn mesh_in(&self, lod: usize, bounds: BoundingBox) -> Option<Mesh> {
        self.lod(lod)
            .map(|mesh| mesh.sliced(bounds).clipped_above(TERRAIN_RENDER_FLOOR))
    }

    /// Clips a display mesh while retaining corrected LOD transitions.
    #[must_use]
    pub fn render_mesh_in(&self, lod: usize, bounds: BoundingBox, clamp_sides: u8) -> Option<Mesh> {
        let mesh = match lod {
            0 => MeshClipper::new(self.terrain.cart_track_detail_mesh()).sliced(
                bounds,
                (clamp_sides != 0).then_some(&self.coarser_lods[0]),
                clamp_sides,
            ),
            1 | 2 => {
                let mesh = self.lod(lod)?;
                self.lod(lod + 1).filter(|_| clamp_sides != 0).map_or_else(
                    || Some(mesh.sliced(bounds)),
                    |coarser| {
                        mesh.sliced_grid_clamped(bounds, 1, coarser, clamp_sides)
                            .pop()
                    },
                )?
            }
            _ => return None,
        };
        Some(
            self.caves
                .cut_surface(mesh.clipped_above(TERRAIN_RENDER_FLOOR)),
        )
    }

    /// Clips a display LOD into one tile batch. The global render mesh is
    /// borrowed and processed once; only returned tile buffers are allocated.
    #[must_use]
    pub fn render_mesh_grid(
        &self,
        lod: usize,
        bounds: BoundingBox,
        divisions: usize,
        clamp_sides: u8,
    ) -> Option<Vec<Mesh>> {
        let mut tiles = match lod {
            0 => MeshClipper::new(self.terrain.cart_track_detail_mesh()).sliced_grid(
                bounds,
                divisions,
                (clamp_sides != 0).then_some(&self.coarser_lods[0]),
                clamp_sides,
            ),
            1 | 2 => {
                let mesh = self.lod(lod)?;
                self.lod(lod + 1).filter(|_| clamp_sides != 0).map_or_else(
                    || mesh.sliced_grid(bounds, divisions),
                    |coarser| mesh.sliced_grid_clamped(bounds, divisions, coarser, clamp_sides),
                )
            }
            _ => return None,
        };
        for tile in &mut tiles {
            *tile = self
                .caves
                .cut_surface(mem::take(tile).clipped_above(TERRAIN_RENDER_FLOOR));
        }
        Some(tiles)
    }

    /// Per-vertex simulation signals for legacy clients: bedrock hardness,
    /// loose cover, river bed and sea proximity. UVs are physical island XY.
    pub fn material_values_for(&self, mesh: &Mesh) -> Vec<Vec4> {
        let coast = self.coastal_field();
        mesh.vertices
            .iter()
            .enumerate()
            .map(|(index, vertex)| {
                let point = mesh
                    .uv
                    .get(index)
                    .copied()
                    .unwrap_or_else(|| vertex.truncate())
                    .clamp(Vec2::ZERO, Vec2::ONE);
                let mut value = self
                    .material
                    .sample(&self.terrain, point)
                    .clamp(Vec4::ZERO, Vec4::ONE);
                if let Some(coast) = coast {
                    value.y *= coast.soil_richness(point);
                }
                if self.caves.excludes(*vertex * ISLAND_WORLD_METRES, 0.5) {
                    value.y = 0.0;
                }
                value
            })
            .collect()
    }

    /// Ground weights sampled from the same LOD0 vertices for each rendered
    /// mesh. RGBA holds dirt in the exposed substrate, grass, river bed and
    /// coastal sand. Stone is the complement of dirt in that substrate.
    #[must_use]
    pub fn surface_weights_for(&self, mesh: &Mesh) -> Vec<Vec4> {
        self.mesh_surface_weights(mesh, false)
    }

    /// Unity RGBA carries soil deficit, grass, river bed and coastal sand.
    #[cfg(feature = "surface-atlas")]
    pub(crate) fn unity_surface_weights_for(&self, mesh: &Mesh) -> Vec<Vec4> {
        self.mesh_surface_weights(mesh, true)
    }

    fn mesh_surface_weights(&self, mesh: &Mesh, atlas_soil_deficit: bool) -> Vec<Vec4> {
        let coast = self.coastal_field();
        mesh.vertices
            .iter()
            .enumerate()
            .map(|(index, vertex)| {
                let point = mesh
                    .uv
                    .get(index)
                    .copied()
                    .unwrap_or_else(|| vertex.truncate())
                    .clamp(Vec2::ZERO, Vec2::ONE);
                let mut weights = if self.caves.excludes(*vertex * ISLAND_WORLD_METRES, 0.5) {
                    Vec4::ZERO
                } else {
                    self.material
                        .sample_surface_weights(&self.terrain, point, atlas_soil_deficit)
                        .clamp(Vec4::ZERO, Vec4::ONE)
                };
                let richness = coast.map_or(1.0, |coast| coast.soil_richness(point));
                if richness < 1.0 {
                    if atlas_soil_deficit {
                        weights.x = (weights.x - 1.0).mul_add(richness, 1.0);
                    }
                    weights.y *= richness;
                }
                if self.polar_coast {
                    weights.y = 0.0;
                }
                weights
            })
            .collect()
    }

    fn coastal_field(&self) -> Option<CoastalStripField> {
        self.coastal_strip.map(|options| CoastalStripField {
            seed: self.seed,
            terrain: self.options,
            options,
        })
    }

    /// Per-vertex environment values for `mesh`: x = forest floor, y = stones.
    /// Values use the same authoritative LOD0 sampling path as the
    /// established material channels.
    pub fn environment_values_for(&self, mesh: &Mesh) -> Vec<Vec2> {
        mesh.vertices
            .iter()
            .enumerate()
            .map(|(index, vertex)| {
                let point = mesh
                    .uv
                    .get(index)
                    .copied()
                    .unwrap_or_else(|| vertex.truncate())
                    .clamp(Vec2::ZERO, Vec2::ONE);
                self.environment
                    .sample(&self.terrain, point)
                    .clamp(Vec2::ZERO, Vec2::ONE)
            })
            .collect()
    }
}

fn append_lake_water(river: &mut Mesh, lake: Mesh) {
    let offset = u32::try_from(river.vertices.len()).expect("bounded water mesh");
    // Negative U tags standing water. Keep planar coordinates for the lake's
    // surface texture and retain the river's bank-distance UVs.
    river.uv.extend(
        lake.vertices
            .iter()
            .map(|point| Vec2::new(-1.0 - point.x, point.y)),
    );
    river.vertices.extend(lake.vertices);
    river.normals.extend(lake.normals);
    river
        .triangles
        .extend(lake.triangles.into_iter().map(|index| index + offset));
}

fn combined_wave_suppression(
    mesh: &Mesh,
    material: &[Vec4],
    submerged_carve: &[f32],
) -> Option<Vec<f32>> {
    if material.len() != mesh.vertices.len() || submerged_carve.len() != mesh.vertices.len() {
        return None;
    }

    let suppression = material
        .iter()
        .zip(submerged_carve)
        .map(|(material, &submerged_carve)| material.z.max(submerged_carve))
        .collect::<Vec<_>>();
    let adjacency = mesh.adjacency();
    let mut expanded = suppression.clone();
    for (vertex, &strength) in suppression.iter().enumerate() {
        if strength <= 0.0 {
            continue;
        }
        for &neighbour in &adjacency[vertex] {
            expanded[neighbour] = expanded[neighbour].max(strength);
        }
    }
    Some(expanded)
}

pub(super) fn sharp_rock_mask(mesh: &Mesh) -> Vec<bool> {
    let _timer = StageTimer::new("material.sharp_rock");
    let adjacency = mesh.adjacency();
    let perimeter = mesh.perimeter_mask();
    mesh.vertices
        .iter()
        .enumerate()
        .map(|(vertex, position)| {
            position.z > 0.0
                && !perimeter[vertex]
                && adjacency[vertex].len() >= 3
                && mesh
                    .normal_displacement_ratio(&adjacency, vertex)
                    .is_some_and(|ratio| ratio > SHARP_ROCK_DISPLACEMENT_RATIO)
        })
        .collect()
}

#[derive(Clone, Copy)]
pub(super) struct GenerationContext {
    pub(super) seed: u64,
    pub(super) options: IslandOptions,
    pub(super) river_source_rule: RiverSourceRule,
    pub(super) coastal_strip: Option<super::coastal_strip::CoastalStripField>,
}

#[derive(Default)]
pub(super) struct GenerationScratch {
    pub(super) method: GenerationMethod,
    pub(super) hydraulic: HydraulicScratch,
    #[cfg(feature = "gpu-generation")]
    pub(super) gpu_particle_erosion: GpuParticleErosionScratch,
    pub(super) bedrock_rates: Vec<f32>,
    // Keep accepted source locations across topology-changing LOD stages.
    river_sources: Vec<Vec2>,
    pub(super) coastal_strip: Option<super::coastal_strip::CoastalStripField>,
}

impl GenerationScratch {
    fn new(method: GenerationMethod) -> Self {
        Self {
            method,
            ..Self::default()
        }
    }
}

impl GenerationContext {
    fn tessellate(self, mesh: &Mesh) -> super::TessellationResult {
        self.coastal_strip.map_or_else(
            || mesh.tessellated_displaced_attributed(DETAIL_DISPLACEMENT_RATIO),
            |field| field.tessellate(mesh),
        )
    }

    fn smooth(self, mesh: &mut Mesh, adjacency: &Adjacency, exclude: impl Fn(Vec3) -> bool + Sync) {
        mesh.smooth_excluding(adjacency, exclude, self.coastal_strip.is_some());
    }

    fn rivers(
        self,
        mesh: &mut Mesh,
        adjacency: &Adjacency,
        retained_sources: &mut Vec<Vec2>,
    ) -> RiverNetwork {
        let ocean = if self.coastal_strip.is_some() {
            crate::rivers::fix_coastal_inland_seas(mesh, adjacency)
        } else {
            fix_inland_seas(mesh, adjacency)
        };
        let excluded = self
            .coastal_strip
            .map(|field| field.river_exclusions(mesh, adjacency))
            .unwrap_or_default();
        let network = RiverNetwork::generate_with_ocean_avoiding_sources(
            mesh,
            adjacency,
            RiverGenerationSettings {
                source_rule: self.river_source_rule,
                channel_settings: self.options.river_channel_settings(),
            },
            ocean,
            self.seed,
            &excluded,
            retained_sources,
        );
        // Only successful traces on this topology survive into the next pass.
        retained_sources.clear();
        retained_sources.extend(network.source_positions());
        network
    }

    pub(super) fn new(seed: u64, options: IslandOptions) -> Self {
        Self {
            seed,
            options,
            river_source_rule: options.river_source_rule(),
            coastal_strip: None,
        }
    }
}

pub(super) fn generate_base(
    seed: u64,
    options: IslandOptions,
    scratch: &mut GenerationScratch,
) -> Result<(Mesh, SurfaceMaterial), String> {
    let _timer = StageTimer::new("generation.base");
    let (mut mesh, mut material) = if let Some(field) = scratch.coastal_strip {
        field.initial()
    } else {
        let points = create_seed_points(seed, options.terrain_size as usize);
        let mut mesh = Mesh::delaunay(&points);
        let adjacency = mesh.adjacency();
        let geology = assign_elevations(&mut mesh, &adjacency, seed, options);
        let mut material = SurfaceMaterial::empty(mesh.vertices.len());
        material.initialize_geology(&mesh, geology);
        material.initialize_soil(&mesh, options.initial_soil_depth_metres);
        (mesh, material)
    };
    let adjacency = mesh.adjacency();
    hydraulic_erode_stage(&mut mesh, &adjacency, &mut material, 0.45, options, scratch)?;
    erode_mesh(&mut mesh, &adjacency, &mut material, options, 5);
    mesh.calculate_normals();
    Ok((mesh, material))
}

fn mutate_surface_preserving_material_volume(
    mesh: &mut Mesh,
    material: &mut SurfaceMaterial,
    mutation: impl FnOnce(&mut Mesh) -> usize,
) -> usize {
    let deposited_volume = material.volume(mesh);
    let mutations = mutation(mesh);
    if mutations > 0 {
        material.rescale_to_volume(mesh, deposited_volume);
    }
    mutations
}

fn optimize_finished_terrain_surface(
    mesh: &mut Mesh,
    material: &mut SurfaceMaterial,
    river_bed: &[bool],
) -> usize {
    const PROTECTED_COAST_HEIGHT_METRES: f32 = 1.0;

    debug_assert_eq!(river_bed.len(), mesh.vertices.len());
    let perimeter = mesh.perimeter_mask();
    let centroid_repairs = mutate_surface_preserving_material_volume(mesh, material, |mesh| {
        repair_projected_foldover_vertices(mesh, &perimeter)
    });

    let protected_height = PROTECTED_COAST_HEIGHT_METRES / ISLAND_WORLD_METRES;
    let mut protected_vertices = perimeter.clone();
    let mut protected_edges = HashSet::<(u32, u32)>::new();
    for triangle in mesh.triangles.chunks_exact(3).filter(|triangle| {
        triangle.iter().any(|&vertex| {
            river_bed[vertex as usize] || mesh.vertices[vertex as usize].z <= protected_height
        })
    }) {
        let [a, b, c] = [triangle[0], triangle[1], triangle[2]];
        for vertex in [a, b, c] {
            protected_vertices[vertex as usize] = true;
        }
        protected_edges.extend([
            (a.min(b), a.max(b)),
            (b.min(c), b.max(c)),
            (c.min(a), c.max(a)),
        ]);
    }
    let refinements = mutate_surface_preserving_material_volume(mesh, material, |mesh| {
        let repairs = mesh.repair_projected_foldovers_preserving(|a, b| {
            protected_edges.contains(&(a.min(b), a.max(b)))
        });
        let vertex_repairs = repair_projected_foldover_vertices(mesh, &protected_vertices);
        repairs + vertex_repairs
    });
    centroid_repairs + refinements
}

fn repair_projected_foldover_vertices(mesh: &mut Mesh, protected: &[bool]) -> usize {
    const MAXIMUM_REPAIR_PASSES: usize = 32;

    debug_assert_eq!(protected.len(), mesh.vertices.len());
    let mut incident_faces = vec![Vec::<usize>::new(); mesh.vertices.len()];
    for (face, triangle) in mesh.triangles.chunks_exact(3).enumerate() {
        for vertex in triangle.iter().map(|&vertex| vertex as usize) {
            incident_faces[vertex].push(face);
        }
    }
    let mut total_repairs = 0;
    for _ in 0..MAXIMUM_REPAIR_PASSES {
        let folded_faces: Vec<usize> = (0..mesh.triangles.len() / 3)
            .filter(|&face| projected_face_area(mesh, face) <= 0.0)
            .collect();
        if folded_faces.is_empty() {
            break;
        }

        let mut pass_repairs = 0;
        for face in folded_faces {
            if projected_face_area(mesh, face) > 0.0 {
                continue;
            }
            let offset = face * 3;
            let candidate = mesh.triangles[offset..offset + 3]
                .iter()
                .map(|&vertex| vertex as usize)
                .filter(|&vertex| !protected[vertex])
                .filter_map(|vertex| {
                    one_ring_centroid_candidate(mesh, &incident_faces[vertex], vertex)
                        .map(|(position, minimum_area)| (vertex, position, minimum_area))
                })
                .max_by(
                    |(left_vertex, left, left_area), (right_vertex, right, right_area)| {
                        left_area
                            .total_cmp(right_area)
                            .then_with(|| {
                                right
                                    .distance_squared(mesh.vertices[*right_vertex])
                                    .total_cmp(&left.distance_squared(mesh.vertices[*left_vertex]))
                            })
                            .then_with(|| right_vertex.cmp(left_vertex))
                    },
                );
            if let Some((vertex, candidate, _)) = candidate {
                mesh.vertices[vertex] = candidate;
                pass_repairs += 1;
            }
        }
        total_repairs += pass_repairs;
        if pass_repairs == 0 {
            break;
        }
    }

    if total_repairs > 0 {
        if !mesh.uv.is_empty() {
            mesh.uv
                .iter_mut()
                .zip(&mesh.vertices)
                .for_each(|(uv, vertex)| *uv = vertex.truncate());
        }
        mesh.calculate_normals();
    }
    total_repairs
}

fn one_ring_centroid_candidate(mesh: &Mesh, faces: &[usize], vertex: usize) -> Option<(Vec3, f32)> {
    const MAXIMUM_PROJECTION_PASSES: usize = 64;
    const MINIMUM_AREA_FRACTION: f32 = 0.01;
    const MINIMUM_AREA: f32 = 1.0e-12;

    let mut neighbours: Vec<usize> = faces
        .iter()
        .flat_map(|&face| {
            let offset = face * 3;
            mesh.triangles[offset..offset + 3]
                .iter()
                .map(|&candidate| candidate as usize)
        })
        .filter(|&candidate| candidate != vertex)
        .collect();
    neighbours.sort_unstable();
    neighbours.dedup();
    if neighbours.len() < 2 {
        return None;
    }
    let centroid = neighbours
        .iter()
        .map(|&neighbour| mesh.vertices[neighbour].truncate())
        .sum::<Vec2>()
        / neighbours.len() as f32;
    let candidate = Vec3::new(centroid.x, centroid.y, mesh.vertices[vertex].z);
    let current_minimum = faces
        .iter()
        .map(|&face| projected_face_area(mesh, face))
        .fold(f32::INFINITY, f32::min);
    let candidate_minimum = faces
        .iter()
        .map(|&face| projected_face_area_with_vertex(mesh, face, vertex, candidate))
        .fold(f32::INFINITY, f32::min);
    if !candidate.is_finite() || !candidate_minimum.is_finite() {
        return None;
    }
    if candidate_minimum > 0.0 {
        return Some((candidate, candidate_minimum));
    }

    let target_area = (faces
        .iter()
        .map(|&face| projected_face_area(mesh, face).abs())
        .sum::<f32>()
        / faces.len().max(1) as f32
        * MINIMUM_AREA_FRACTION)
        .max(MINIMUM_AREA);
    let mut projected = candidate;
    for _ in 0..MAXIMUM_PROJECTION_PASSES {
        let mut complete = true;
        for &face in faces {
            let area = projected_face_area_with_vertex(mesh, face, vertex, projected);
            if area >= target_area {
                continue;
            }
            let gradient = Vec2::new(
                projected_face_area_with_vertex(mesh, face, vertex, projected + Vec3::X) - area,
                projected_face_area_with_vertex(mesh, face, vertex, projected + Vec3::Y) - area,
            );
            let gradient_length_squared = gradient.length_squared();
            if gradient_length_squared <= f32::MIN_POSITIVE || !gradient_length_squared.is_finite()
            {
                return None;
            }
            projected += (gradient * ((target_area - area) / gradient_length_squared)).extend(0.0);
            complete = false;
        }
        if complete {
            let minimum_area = faces
                .iter()
                .map(|&face| projected_face_area_with_vertex(mesh, face, vertex, projected))
                .fold(f32::INFINITY, f32::min);
            return (projected.is_finite() && minimum_area > 0.0)
                .then_some((projected, minimum_area));
        }
    }

    (candidate_minimum > current_minimum + 1.0e-12).then_some((candidate, candidate_minimum))
}

pub(super) fn generate_lod2(
    base: &Mesh,
    material: SurfaceMaterial,
    context: GenerationContext,
    scratch: &mut GenerationScratch,
) -> Result<(Mesh, SurfaceMaterial), String> {
    let _timer = StageTimer::new("generation.lod2");
    let tessellation = context.tessellate(base);
    let (mut mesh, mut material) = material.into_tessellated(base, tessellation);
    let adjacency = mesh.adjacency();
    context.smooth(&mut mesh, &adjacency, |_| false);
    hydraulic_erode_stage(
        &mut mesh,
        &adjacency,
        &mut material,
        0.55,
        context.options,
        scratch,
    )?;
    erode_mesh(&mut mesh, &adjacency, &mut material, context.options, 4);
    let mut rivers = context.rivers(&mut mesh, &adjacency, &mut scratch.river_sources);
    rivers.shape_with_settings(
        &mut mesh,
        &adjacency,
        &mut material,
        RiverShapeOptions {
            smooth: true,
            form_deltas: true,
            waterfall_placement: WaterfallPlacement::Disabled,
            channel_settings: context.options.river_channel_settings(),
        },
    );
    mesh.calculate_normals();
    Ok((mesh, material))
}

pub(super) fn generate_first_lod1(
    lod2: &Mesh,
    material: SurfaceMaterial,
    context: GenerationContext,
    scratch: &mut GenerationScratch,
) -> Result<(Mesh, SurfaceMaterial), String> {
    let _timer = StageTimer::new("generation.lod1.first");
    let tessellation = context.tessellate(lod2);
    let (mut mesh, mut material) = material.into_tessellated(lod2, tessellation);
    let adjacency = mesh.adjacency();
    context.smooth(&mut mesh, &adjacency, |_| false);
    hydraulic_erode_stage(
        &mut mesh,
        &adjacency,
        &mut material,
        0.65,
        context.options,
        scratch,
    )?;
    erode_mesh(&mut mesh, &adjacency, &mut material, context.options, 4);
    let mut rivers = context.rivers(&mut mesh, &adjacency, &mut scratch.river_sources);
    rivers.shape_with_settings(
        &mut mesh,
        &adjacency,
        &mut material,
        RiverShapeOptions {
            smooth: false,
            form_deltas: true,
            waterfall_placement: WaterfallPlacement::Disabled,
            channel_settings: context.options.river_channel_settings(),
        },
    );
    mesh.calculate_normals();
    Ok((mesh, material))
}

pub(super) fn generate_broad_lod0(
    lod1: &Mesh,
    material: SurfaceMaterial,
    context: GenerationContext,
    scratch: &mut GenerationScratch,
) -> Result<(Mesh, SurfaceMaterial), String> {
    let _timer = StageTimer::new("generation.lod0.broad");
    let tessellation = context.tessellate(lod1);
    let (mut mesh, mut material) = material.into_tessellated(lod1, tessellation);
    mutate_surface_preserving_material_volume(
        &mut mesh,
        &mut material,
        Mesh::optimize_surface_triangulation,
    );
    let adjacency = mesh.adjacency();
    context.smooth(&mut mesh, &adjacency, |_| false);
    hydraulic_erode_stage(
        &mut mesh,
        &adjacency,
        &mut material,
        0.8,
        context.options,
        scratch,
    )?;
    mesh.calculate_normals();

    let tessellation = context.tessellate(&mesh);
    (mesh, material) = material.into_tessellated(&mesh, tessellation);
    let adjacency = mesh.adjacency();
    hydraulic_erode_stage(
        &mut mesh,
        &adjacency,
        &mut material,
        0.75,
        context.options,
        scratch,
    )?;
    erode_mesh(&mut mesh, &adjacency, &mut material, context.options, 2);
    let mut rivers = context.rivers(&mut mesh, &adjacency, &mut scratch.river_sources);
    rivers.shape_with_settings(
        &mut mesh,
        &adjacency,
        &mut material,
        RiverShapeOptions {
            smooth: true,
            form_deltas: true,
            waterfall_placement: WaterfallPlacement::Disabled,
            channel_settings: context.options.river_channel_settings(),
        },
    );
    context.smooth(&mut mesh, &adjacency, |point| point.z < 0.0);
    Ok((mesh, material))
}

pub(super) fn generate_detail_lod0(
    mut lod0: Mesh,
    mut material: SurfaceMaterial,
    context: GenerationContext,
    scratch: &mut GenerationScratch,
) -> Result<(Mesh, SurfaceMaterial), String> {
    let _timer = StageTimer::new("generation.lod0.detail");
    if context.coastal_strip.is_none() {
        coastal_uplift::prepare(&mut lod0, &mut material);
    }
    let tessellation = context.tessellate(&lod0);
    let (mut mesh, mut material) = material.into_tessellated(&lod0, tessellation);
    let adjacency = mesh.adjacency();
    hydraulic_erode_stage_depositing_across_sea(
        &mut mesh,
        &adjacency,
        &mut material,
        0.5,
        context.options,
        scratch,
    )?;
    context.smooth(&mut mesh, &adjacency, |point| point.z < 0.0);
    context.smooth(&mut mesh, &adjacency, |point| point.z >= 0.0);
    Ok((mesh, material))
}

/// Runs the second adaptive LOD1 shaping pass while keeping flatter faces at
/// their existing density.
pub(super) fn refine_lod1_again(
    lod1: &Mesh,
    material: SurfaceMaterial,
    context: GenerationContext,
    scratch: &mut GenerationScratch,
) -> Result<(Mesh, SurfaceMaterial), String> {
    let _timer = StageTimer::new("generation.lod1.refine");
    let tessellation = context.tessellate(lod1);
    let (mut refined, mut material) = material.into_tessellated(lod1, tessellation);
    let adjacency = refined.adjacency();
    context.smooth(&mut refined, &adjacency, |_| false);
    hydraulic_erode_stage(
        &mut refined,
        &adjacency,
        &mut material,
        0.7,
        context.options,
        scratch,
    )?;
    erode_mesh(&mut refined, &adjacency, &mut material, context.options, 3);
    let mut rivers = context.rivers(&mut refined, &adjacency, &mut scratch.river_sources);
    rivers.shape_with_settings(
        &mut refined,
        &adjacency,
        &mut material,
        RiverShapeOptions {
            smooth: false,
            form_deltas: true,
            waterfall_placement: WaterfallPlacement::Disabled,
            channel_settings: context.options.river_channel_settings(),
        },
    );
    refined.calculate_normals();
    Ok((refined, material))
}

#[derive(Clone, Copy, Debug)]
pub(super) struct DistanceState {
    pub(super) cost: f32,
    pub(super) vertex: usize,
}

impl PartialEq for DistanceState {
    fn eq(&self, other: &Self) -> bool {
        self.vertex == other.vertex && self.cost.to_bits() == other.cost.to_bits()
    }
}

impl Eq for DistanceState {}

impl PartialOrd for DistanceState {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for DistanceState {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .cost
            .total_cmp(&self.cost)
            .then_with(|| other.vertex.cmp(&self.vertex))
    }
}

pub(super) fn create_seed_points(seed: u64, count: usize) -> Vec<Vec2> {
    let mut rng = Rng::new(seed);
    let mut points = Vec::with_capacity(count);
    for _ in 0..count.saturating_sub(8) {
        points.push(Vec2::new(rng.unit(), rng.unit()));
    }
    points.extend([
        Vec2::new(0.0, 0.0),
        Vec2::new(0.0, 0.5),
        Vec2::new(0.0, 1.0),
        Vec2::new(0.5, 1.0),
        Vec2::new(1.0, 1.0),
        Vec2::new(1.0, 0.5),
        Vec2::new(1.0, 0.0),
        Vec2::new(0.5, 0.0),
    ]);
    points
}

/// Automatic island factories opt into this check before requesting generation.
/// Use the same initial classification as generation; do not erode or refine.
pub(crate) fn resolve_land_mass_offset(seed: u64, options: IslandOptions) -> f32 {
    if options.land_mass_offset >= 0.0 {
        return options.land_mass_offset;
    }
    let points = create_seed_points(seed, options.terrain_size as usize);
    let mut mesh = Mesh::delaunay(&points);
    let adjacency = mesh.adjacency();
    assign_elevations(&mut mesh, &adjacency, seed, options);
    if mesh.vertices.iter().any(|vertex| vertex.z > 0.0) {
        options.land_mass_offset
    } else {
        0.0
    }
}

pub(super) fn assign_elevations(
    mesh: &mut Mesh,
    adjacency: &Adjacency,
    seed: u64,
    options: IslandOptions,
) -> GeologyField {
    let terrain_noise = geology::TerrainNoiseSettings::from(options);
    let geology = GeologyField::calibrated(
        seed,
        terrain_noise,
        mesh.vertices.iter().map(|vertex| vertex.truncate()),
    );
    let scores: Vec<f32> = mesh
        .vertices
        .iter()
        .map(|vertex| {
            let dx = vertex.x.mul_add(2.0, -1.0);
            let dy = vertex.y.mul_add(2.0, -1.0);
            let radius = dx.hypot(dy);
            geology::terrain_noise(seed, vertex.truncate(), terrain_noise)
                .height_component(terrain_noise)
                + 0.82
                - radius.powf(1.65)
        })
        .collect();
    let mut ranked = scores.clone();
    ranked.sort_unstable_by(f32::total_cmp);
    let sea_index = ((ranked.len() - 1) as f32 * options.water_ratio) as usize;
    let sea_level = ranked[sea_index];
    let candidate_sea: Vec<bool> = scores
        .iter()
        .map(|score| *score + options.land_mass_offset < sea_level)
        .collect();
    let sea = connected_ocean_from_perimeter(&candidate_sea, mesh.perimeter_vertices(), adjacency);

    let distance_to_sea = graph_distances(mesh, adjacency, &sea);
    let land: Vec<bool> = sea.iter().map(|value| !value).collect();
    if land.iter().all(|is_land| !is_land) {
        let seabed = -options.max_height * 0.28;
        mesh.vertices
            .iter_mut()
            .for_each(|vertex| vertex.z = seabed);
        return geology;
    }
    let distance_to_land = graph_distances(mesh, adjacency, &land);
    let max_land = distance_to_sea
        .iter()
        .zip(&land)
        .filter_map(|(distance, is_land)| is_land.then_some(*distance))
        .fold(f32::EPSILON, f32::max);
    let max_sea = distance_to_land
        .iter()
        .zip(&sea)
        .filter_map(|(distance, is_sea)| is_sea.then_some(*distance))
        .fold(f32::EPSILON, f32::max);

    for (index, vertex) in mesh.vertices.iter_mut().enumerate() {
        vertex.z = if sea[index] {
            -distance_to_land[index] / max_sea * options.max_height * 0.28
        } else {
            let normalized = distance_to_sea[index] / max_land;
            normalized.powf(options.coastal_slope_multiplier.max(0.1)) * options.max_height
        };
    }
    geology
}

fn connected_ocean_from_perimeter(
    candidate_sea: &[bool],
    perimeter: impl IntoIterator<Item = usize>,
    adjacency: &Adjacency,
) -> Vec<bool> {
    debug_assert_eq!(candidate_sea.len(), adjacency.len());
    let mut sea = vec![false; candidate_sea.len()];
    let mut fringe = Vec::new();
    for vertex in perimeter {
        if vertex < sea.len() && !sea[vertex] {
            sea[vertex] = true;
            fringe.push(vertex);
        }
    }
    while let Some(vertex) = fringe.pop() {
        for &neighbour in &adjacency[vertex] {
            if candidate_sea[neighbour] && !sea[neighbour] {
                sea[neighbour] = true;
                fringe.push(neighbour);
            }
        }
    }
    sea
}

fn deepen_seabed(mesh: &mut Mesh, distance_to_land: &[f32], ratio: f32) {
    debug_assert_eq!(mesh.vertices.len(), distance_to_land.len());
    if ratio == 0.0 {
        return;
    }
    for (vertex, &distance) in mesh.vertices.iter_mut().zip(distance_to_land) {
        // Entirely submerged maps have no land target and therefore infinite
        // graph distances. Keep their existing finite bed rather than inventing a coast.
        if vertex.z < 0.0 && distance.is_finite() {
            vertex.z -= distance * ratio;
        }
    }
}

pub(super) fn graph_distances(mesh: &Mesh, adjacency: &Adjacency, target: &[bool]) -> Vec<f32> {
    let mut distances = vec![f32::INFINITY; mesh.vertices.len()];
    let mut queue = BinaryHeap::new();
    for (vertex, &is_target) in target.iter().enumerate() {
        if is_target {
            distances[vertex] = 0.0;
            queue.push(DistanceState { cost: 0.0, vertex });
        }
    }
    while let Some(DistanceState { cost, vertex }) = queue.pop() {
        if cost > distances[vertex] {
            continue;
        }
        for &neighbour in &adjacency[vertex] {
            let edge =
                (mesh.vertices[vertex].truncate() - mesh.vertices[neighbour].truncate()).length();
            let next = cost + edge;
            if next < distances[neighbour] {
                distances[neighbour] = next;
                queue.push(DistanceState {
                    cost: next,
                    vertex: neighbour,
                });
            }
        }
    }
    distances
}

fn sea_proximity_strengths(mesh: &Mesh, adjacency: &Adjacency, sea: &[bool]) -> Vec<f32> {
    let full_strength_distance = SEA_PROXIMITY_FULL_STRENGTH_METRES / ISLAND_WORLD_METRES;
    let fade_distance = (SEA_PROXIMITY_ZERO_STRENGTH_METRES - SEA_PROXIMITY_FULL_STRENGTH_METRES)
        / ISLAND_WORLD_METRES;
    graph_distances(mesh, adjacency, sea)
        .into_iter()
        .map(|distance| (1.0 - (distance - full_strength_distance) / fade_distance).clamp(0.0, 1.0))
        .collect()
}

#[cfg(test)]
mod height_map_tests {
    use super::*;

    #[test]
    fn height_map_samples_precise_final_faces_on_the_requested_lattice() {
        let mut island = Island::generate(
            42,
            IslandOptions {
                terrain_size: 16,
                ..IslandOptions::default()
            },
        )
        .unwrap();
        let point = Vec2::new(0.25, 0.5);
        let side = 1.0 / 8192.0;
        island.terrain = Terrain::new(Mesh {
            vertices: vec![
                (point - Vec2::splat(side)).extend(0.0),
                (point + Vec2::new(side, -side)).extend(6.0),
                (point + Vec2::Y * side).extend(0.0),
            ],
            triangles: vec![0, 1, 2],
            ..Mesh::default()
        });
        let map = island.height_map(9, 9);
        assert_eq!(map.len(), 81);
        assert!((map[4 * 9 + 2] - 1.5).abs() < f32::EPSILON);
        assert!(island.terrain.sample(point.x, point.y).abs() < f32::EPSILON);
        assert!(island.height_map(0, 9).is_empty());
        assert!(island.height_map(9, 0).is_empty());
    }
}

#[cfg(test)]
mod sea_proximity_tests {
    use std::io::Cursor;

    use super::*;

    #[test]
    fn seabed_deepening_uses_horizontal_graph_distance_and_can_be_disabled() {
        let mut mesh = Mesh {
            vertices: vec![
                Vec3::new(0.0, 0.0, 0.01),
                Vec3::new(0.0, 0.1, 0.0),
                Vec3::new(0.1, 0.0, -0.001),
                Vec3::new(0.2, 0.0, -0.001),
            ],
            triangles: vec![0, 1, 2, 1, 2, 3],
            ..Mesh::default()
        };
        let original = mesh.vertices.clone();
        let distances = graph_distances(&mesh, &mesh.adjacency(), &[true, true, false, false]);
        deepen_seabed(&mut mesh, &distances, 0.0);
        assert_eq!(mesh.vertices, original);
        deepen_seabed(&mut mesh, &distances, 0.1);
        assert_eq!(&mesh.vertices[..2], &original[..2]);
        assert!((mesh.vertices[2].z - (-0.011)).abs() < 1.0e-7);
        assert!((mesh.vertices[3].z - (-0.021)).abs() < 1.0e-7);

        let no_land = graph_distances(&mesh, &mesh.adjacency(), &[false; 4]);
        let finite_bed = mesh.vertices.clone();
        deepen_seabed(&mut mesh, &no_land, 0.1);
        assert_eq!(mesh.vertices, finite_bed);
    }

    #[test]
    fn final_seabed_deepening_survives_generation_and_lod_rebuild() {
        let options = IslandOptions {
            terrain_size: 65,
            seabed_depth_distance_ratio: 0.0,
            ..IslandOptions::default()
        };
        let original = Island::generate(2018, options).unwrap();
        let deepened = Island::generate(
            2018,
            IslandOptions {
                seabed_depth_distance_ratio: 0.1,
                ..options
            },
        )
        .unwrap();
        assert_eq!(original.distance_to_land, deepened.distance_to_land);
        let mut changed = 0;
        for ((before, after), &distance) in original
            .terrain
            .vertices()
            .iter()
            .zip(deepened.terrain.vertices())
            .zip(&original.distance_to_land)
        {
            assert_eq!(before.truncate(), after.truncate());
            if before.z < 0.0 && distance.is_finite() {
                assert!((after.z - (before.z - 0.1 * distance)).abs() < 1.0e-7);
                changed += usize::from(after.z < before.z);
            } else {
                assert_eq!(before, after);
            }
        }
        assert!(
            changed > 100,
            "a real island must have its offshore shelves lowered"
        );
        // Check exact positions without scanning the full bed for every LOD vertex.
        let position = |point: &Vec3| point.to_array().map(f32::to_bits);
        let bed: HashSet<_> = deepened.terrain.vertices().iter().map(position).collect();
        for lod in &deepened.coarser_lods {
            for vertex in &lod.vertices {
                assert!(
                    bed.contains(&position(vertex)),
                    "LOD must use the final bed"
                );
            }
        }
    }

    #[test]
    fn seabed_deepening_rejects_invalid_ratios() {
        for ratio in [-0.1, 1.1, f32::NAN, f32::INFINITY] {
            let error = IslandOptions {
                seabed_depth_distance_ratio: ratio,
                ..IslandOptions::default()
            }
            .validate()
            .unwrap_err();
            assert!(error.contains("seabed_depth_distance_ratio"));
        }
    }

    #[test]
    fn automatic_land_offset_rescues_the_submerged_factory_cell() {
        let options = IslandOptions {
            max_height: 0.212_369_93,
            water_ratio: 0.899_575_4,
            slope_multiplier: 0.988_750_64,
            coastal_slope_multiplier: 1.991_407_5,
            continental_noise_frequency: 3.352_553_1,
            continental_noise_strength: 0.606_563_1,
            detail_noise_frequency: 24.612_303,
            detail_noise_strength: 0.393_436_9,
            land_mass_offset: -0.399_528_2,
            ..IslandOptions::default()
        };
        let seed = 677_934_609;
        assert_eq!(resolve_land_mass_offset(seed, options), 0.0);
        let points = create_seed_points(seed, options.terrain_size as usize);
        let mut mesh = Mesh::delaunay(&points);
        let adjacency = mesh.adjacency();
        assign_elevations(&mut mesh, &adjacency, seed, options);
        assert!(mesh.vertices.iter().all(|vertex| vertex.z < 0.0));
        assign_elevations(
            &mut mesh,
            &adjacency,
            seed,
            IslandOptions {
                land_mass_offset: 0.0,
                ..options
            },
        );
        assert!(mesh.vertices.iter().any(|vertex| vertex.z > 0.0));
    }

    #[test]
    fn automatic_land_offset_preserves_a_surviving_archipelago() {
        let options = IslandOptions {
            water_ratio: 0.776_804_57,
            continental_noise_frequency: 3.961_108_7,
            continental_noise_strength: 0.051_644_36,
            detail_noise_frequency: 26.843_174,
            detail_noise_strength: 0.948_355_6,
            land_mass_offset: -0.241_722_4,
            ..IslandOptions::default()
        };
        assert_eq!(
            resolve_land_mass_offset(2_055_219_424, options),
            options.land_mass_offset
        );
        for offset in [0.0, 0.1] {
            assert_eq!(
                resolve_land_mass_offset(
                    42,
                    IslandOptions {
                        land_mass_offset: offset,
                        ..options
                    }
                ),
                offset
            );
        }
    }

    #[test]
    fn completely_submerged_profile_produces_a_finite_seabed() {
        let options = IslandOptions {
            water_ratio: 0.95,
            land_mass_offset: -2.0,
            terrain_size: 1_024,
            ..IslandOptions::default()
        };
        let points = create_seed_points(1_767_380_820, options.terrain_size as usize);
        let mut mesh = Mesh::delaunay(&points);
        let adjacency = mesh.adjacency();

        assign_elevations(&mut mesh, &adjacency, 1_767_380_820, options);

        let expected = -options.max_height * 0.28;
        assert!(mesh.vertices.iter().all(|vertex| vertex.is_finite()));
        assert!(
            mesh.vertices
                .iter()
                .all(|vertex| (vertex.z - expected).abs() <= f32::EPSILON)
        );
    }

    #[test]
    fn tessellation_edge_flips_preserve_deposited_material_volume() {
        let mut mesh = Mesh {
            vertices: vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(2.0, 0.0, 0.0),
                Vec3::new(2.0, 1.0, 8.0),
                Vec3::new(0.0, 1.0, 0.0),
            ],
            triangles: vec![0, 1, 2, 0, 2, 3],
            ..Mesh::default()
        };
        mesh.calculate_normals();
        let mut material = SurfaceMaterial::empty(mesh.vertices.len());
        material.depths_mut().copy_from_slice(&[0.1, 0.2, 0.4, 0.8]);
        let volume = material.volume(&mesh);

        let flips = mutate_surface_preserving_material_volume(
            &mut mesh,
            &mut material,
            Mesh::optimize_surface_triangulation,
        );

        assert_eq!(flips, 1);
        assert_eq!(material.depths().len(), mesh.vertices.len());
        assert!((material.volume(&mesh) - volume).abs() <= volume * 1.0e-6);
    }

    #[test]
    fn local_vertex_repair_untangles_a_fold_with_no_valid_diagonal() {
        let mut mesh = Mesh {
            vertices: vec![
                Vec3::new(0.0, 0.0, 1.0),
                Vec3::new(1.0, 0.0, 2.0),
                Vec3::new(-0.1, 0.5, 3.0),
                Vec3::new(0.0, 1.0, 4.0),
            ],
            triangles: vec![0, 1, 2, 0, 2, 3],
            ..Mesh::default()
        };
        let original_heights: Vec<f32> = mesh.vertices.iter().map(|vertex| vertex.z).collect();

        assert_eq!(mesh.projected_foldover_count(), 1);
        assert_eq!(mesh.repair_projected_foldovers_preserving(|_, _| false), 0);
        let repairs = repair_projected_foldover_vertices(&mut mesh, &[false; 4]);

        assert_eq!(repairs, 1);
        assert_eq!(mesh.projected_foldover_count(), 0);
        assert_eq!(
            mesh.vertices
                .iter()
                .map(|vertex| vertex.z)
                .collect::<Vec<_>>(),
            original_heights
        );
    }

    #[test]
    fn local_vertex_repair_moves_a_folded_apex_to_its_one_ring_centroid() {
        let mut mesh = Mesh {
            vertices: vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(1.0, 1.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(1.2, 0.5, 2.0),
            ],
            triangles: vec![4, 0, 1, 4, 1, 2, 4, 2, 3, 4, 3, 0],
            ..Mesh::default()
        };

        assert_eq!(mesh.projected_foldover_count(), 1);
        let repairs =
            repair_projected_foldover_vertices(&mut mesh, &[true, true, true, true, false]);

        assert_eq!(repairs, 1);
        assert_eq!(mesh.projected_foldover_count(), 0);
        assert_eq!(mesh.vertices[4], Vec3::new(0.5, 0.5, 2.0));
        assert_eq!(mesh.triangles.len(), 12);
    }

    #[test]
    fn sea_proximity_stays_full_for_two_metres_then_fades_to_twenty() {
        let distances_metres = [0.0_f32, 2.0, 11.0, 20.0, 30.0];
        let row_spacing = 1.0 / ISLAND_WORLD_METRES;
        let mesh = Mesh {
            vertices: distances_metres
                .into_iter()
                .flat_map(|distance_metres| {
                    let x = distance_metres / ISLAND_WORLD_METRES;
                    [Vec3::new(x, 0.0, 0.0), Vec3::new(x, row_spacing, 0.0)]
                })
                .collect(),
            triangles: vec![
                0, 2, 3, 0, 3, 1, 2, 4, 5, 2, 5, 3, 4, 6, 7, 4, 7, 5, 6, 8, 9, 6, 9, 7,
            ],
            ..Mesh::default()
        };
        let adjacency = mesh.adjacency();
        let sea = [
            true, true, false, false, false, false, false, false, false, false,
        ];

        let strengths = sea_proximity_strengths(&mesh, &adjacency, &sea);

        for (column, expected) in [1.0_f32, 1.0, 0.5, 0.0, 0.0].into_iter().enumerate() {
            for row in 0..2 {
                let actual = strengths[column * 2 + row];
                assert!((actual - expected).abs() < 1.0e-6);
            }
        }
    }

    #[test]
    fn version_sixteen_payload_uses_default_forest_options() {
        let mut bytes = b"MOTURS\0\x10".to_vec();
        bytes.extend(77_u64.to_le_bytes());
        for value in [
            0.2_f32, 0.6, 1.3, 1.0, 1.0, 1.5, 12.0, 0.05, 4.0, 9.0, 2.0, 14.0, 0.35, 2.0,
        ] {
            bytes.extend(value.to_le_bytes());
        }
        bytes.extend(24_u32.to_le_bytes());

        let mut reader = SavedIslandReader::new(Cursor::new(bytes)).unwrap();
        let (_, forest_options) = reader.read_options().unwrap();

        assert_eq!(forest_options, ForestOptions::default());
    }

    #[test]
    fn saved_generation_methods_are_backward_compatible() {
        let mut current = SavedIslandReader::new(Cursor::new(b"MOTURS\0\x14\x01")).unwrap();
        assert_eq!(
            current.read_generation_method().unwrap(),
            GenerationMethod::Gpu
        );

        let mut legacy = SavedIslandReader::new(Cursor::new(b"MOTURS\0\x11")).unwrap();
        assert_eq!(
            legacy.read_generation_method().unwrap(),
            GenerationMethod::Cpu
        );
    }

    #[test]
    fn saved_generation_method_rejects_unknown_tags() {
        let mut reader = SavedIslandReader::new(Cursor::new(b"MOTURS\0\x14\xff")).unwrap();
        let error = reader.read_generation_method().unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn version_eighteen_payload_uses_default_terrain_noise() {
        let mut bytes = b"MOTURS\0\x12".to_vec();
        bytes.extend(77_u64.to_le_bytes());
        for value in [
            0.2_f32, 0.6, 1.3, 1.0, 1.0, 1.5, 12.0, 0.05, 4.0, 9.0, 2.0, 14.0, 0.35, 2.0,
        ] {
            bytes.extend(value.to_le_bytes());
        }
        bytes.extend(24_u32.to_le_bytes());
        let forest = ForestOptions::default();
        bytes.extend(forest.patch_size_metres.to_le_bytes());
        bytes.extend(forest.noise_threshold.to_le_bytes());
        bytes.push(forest.noise_octaves);
        bytes.extend(forest.snowline_metres.to_le_bytes());
        bytes.push(forest.prototype_count);
        bytes.extend(forest.minimum_scale.to_le_bytes());
        bytes.extend(forest.maximum_scale.to_le_bytes());
        bytes.push(GenerationMethod::Cpu.tag());

        let mut reader = SavedIslandReader::new(Cursor::new(bytes)).unwrap();
        let (options, _) = reader.read_options().unwrap();
        let defaults = IslandOptions::default();

        for (actual, expected) in [
            (
                options.continental_noise_frequency,
                defaults.continental_noise_frequency,
            ),
            (
                options.continental_noise_strength,
                defaults.continental_noise_strength,
            ),
            (
                options.detail_noise_frequency,
                defaults.detail_noise_frequency,
            ),
            (
                options.detail_noise_strength,
                defaults.detail_noise_strength,
            ),
        ] {
            assert_eq!(actual.to_bits(), expected.to_bits());
        }
    }

    #[test]
    fn ocean_always_contains_the_mesh_perimeter() {
        let mesh = Mesh {
            vertices: vec![Vec3::ZERO; 3],
            triangles: vec![0, 1, 2],
            ..Mesh::default()
        };
        let sea = connected_ocean_from_perimeter(&[false; 3], [0, 2], &mesh.adjacency());

        assert_eq!(sea, [true, false, true]);
    }

    #[test]
    fn newly_submerged_candidates_connect_to_the_perimeter_ocean() {
        let mesh = Mesh {
            vertices: vec![Vec3::ZERO; 3],
            triangles: vec![0, 1, 2],
            ..Mesh::default()
        };
        let sea = connected_ocean_from_perimeter(&[false, true, false], [0, 2], &mesh.adjacency());

        assert!(sea.into_iter().all(|is_sea| is_sea));
    }

    #[test]
    fn sea_wave_suppression_unions_river_channels_and_expands_one_ring() {
        let mesh = Mesh {
            vertices: vec![Vec3::ZERO; 4],
            triangles: vec![0, 1, 2, 1, 3, 2],
            ..Mesh::default()
        };
        let material = [
            Vec4::new(0.0, 0.0, 1.0, 0.0),
            Vec4::ZERO,
            Vec4::ZERO,
            Vec4::ZERO,
        ];

        let suppression =
            combined_wave_suppression(&mesh, &material, &[0.0, 0.0, 0.0, 0.5]).unwrap();

        assert_eq!(suppression, [1.0, 1.0, 1.0, 0.5]);
        assert!(combined_wave_suppression(&mesh, &material, &[0.0]).is_none());
    }

    #[test]
    fn sea_wave_suppression_does_not_expand_recursively() {
        let mesh = Mesh {
            vertices: vec![Vec3::ZERO; 5],
            triangles: vec![0, 1, 2, 1, 3, 2, 2, 3, 4],
            ..Mesh::default()
        };
        let material = [
            Vec4::new(0.0, 0.0, 1.0, 0.0),
            Vec4::ZERO,
            Vec4::ZERO,
            Vec4::ZERO,
            Vec4::ZERO,
        ];

        let suppression = combined_wave_suppression(&mesh, &material, &[0.0; 5]).unwrap();

        assert_eq!(suppression, [1.0, 1.0, 1.0, 0.0, 0.0]);
    }
}

#[cfg(test)]
#[path = "generation/river_source_tests.rs"]
mod river_source_tests;

#[cfg(test)]
mod progress_tests {
    use super::*;

    #[test]
    fn generation_progress_preserves_island_and_coastal_output() {
        let options = IslandOptions {
            terrain_size: 16,
            ..IslandOptions::default()
        };
        for strip in [None, Some(CoastalStripOptions::default())] {
            let generate = |progress| {
                Island::generate_with_shape(
                    73,
                    options,
                    strip,
                    ForestOptions::default(),
                    ReedOptions::default(),
                    FernOptions::default(),
                    CaveOptions::default(),
                    CaveNetworkOptions::default(),
                    CaveWalkOptions::default(),
                    GenerationMethod::Cpu,
                    progress,
                )
                .unwrap()
            };
            let word = AtomicU32::new(0);
            let expected = generate(None);
            assert_eq!(word.load(AtomicOrdering::Relaxed), 0);
            let observed = generate(Some(&word));
            assert_eq!(word.load(AtomicOrdering::Relaxed), 18);
            assert!(
                expected == observed,
                "progress changed terrain for {strip:?}"
            );
        }
    }
}
