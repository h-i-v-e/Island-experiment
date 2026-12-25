//! Conforming local refinement of the resident terrain before any town exports.
use super::{
    Island, Terrain, TriangleIndex,
    coastal_strip::{CoastalStripField, REAR_BLEND_METRES},
    forest_edge_shrubs::SHRUB_RADIUS_METRES,
    lod::simplify_graded_lods,
};
use crate::{ISLAND_WORLD_METRES, Mesh, Vec2, mesh::EdgeSplitStencil, roads::RoadNetwork};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    mem,
    ops::{Add, Mul},
};

const COASTAL_COLLAR_METRES: f32 = 30.;
const SEAWARD_MARGIN_METRES: f32 = 2.;
const PAVEMENT_EDGE_MAX_METRES: f32 = 0.4;
const PAVEMENT_EDGE_MIN_METRES: f32 = 0.125;
const SHOULDER_EDGE_METRES: f32 = 0.8;
const MAXIMUM_NATIVE_CUT_METRES: f32 = 4.;
pub(super) const MAXIMUM_SUBGRID_RAISE_METRES: f32 = 0.25;
const MAXIMUM_ADDED_VERTICES: usize = 300_000;
const CORRIDOR_INDEX_SIZE: usize = 64;

/// An island-local XY metre rectangle reserved from town earthworks.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TownProtectedTerrain {
    pub min: [f32; 2],
    pub max: [f32; 2],
}

impl TownProtectedTerrain {
    #[must_use]
    pub fn is_valid(self) -> bool {
        let (min, max) = self.bounds();
        min.is_finite() && max.is_finite() && min.cmplt(max).all()
    }

    fn bounds(self) -> (Vec2, Vec2) {
        (Vec2::from_array(self.min), Vec2::from_array(self.max))
    }

    fn new(min: Vec2, max: Vec2) -> Self {
        Self {
            min: min.to_array(),
            max: max.to_array(),
        }
    }
}

impl Island {
    /// Areas reserved for tile collars, cave support, standing water and harbour works.
    #[must_use]
    pub fn town_protected_terrain(&self) -> Vec<TownProtectedTerrain> {
        self.town_road_protection(true)
    }

    pub(crate) fn town_road_protection(&self, reserve_landing: bool) -> Vec<TownProtectedTerrain> {
        let mut areas = self.town_protected_ground();
        if let Some(harbour) = &self.harbour {
            // The precise-sampling bounds include the graded bank behind the
            // quay. A road specifically connecting to it needs that bank open.
            let [min, max] = self
                .terrain
                .harbour_sampling_bounds
                .filter(|_| reserve_landing)
                .map_or_else(
                    || harbour.excavation_bounds(),
                    |bounds| bounds.map(|point| point * ISLAND_WORLD_METRES),
                );
            areas.push(TownProtectedTerrain::new(min, max));
            for clearance in harbour
                .wall_clearances()
                .into_iter()
                .chain([if reserve_landing {
                    harbour.layout.quay_clearance()
                } else {
                    harbour.layout.warehouse_clearance()
                }])
            {
                let (sine, cosine) = clearance.yaw.sin_cos();
                let [width, length] = clearance.half_extents;
                let extent = Vec2::new(
                    cosine.abs().mul_add(width, sine.abs() * length),
                    sine.abs().mul_add(width, cosine.abs() * length),
                );
                let centre = Vec2::from_array(clearance.centre);
                areas.push(TownProtectedTerrain::new(centre - extent, centre + extent));
            }
        }
        areas
    }

    pub(super) fn town_protected_ground(&self) -> Vec<TownProtectedTerrain> {
        let size = ISLAND_WORLD_METRES;
        let rear_collar = if self.coastal_strip.is_some() {
            REAR_BLEND_METRES
        } else {
            COASTAL_COLLAR_METRES
        };
        let mut areas = vec![
            TownProtectedTerrain::new(Vec2::ZERO, Vec2::new(COASTAL_COLLAR_METRES, size)),
            TownProtectedTerrain::new(
                Vec2::new(size - COASTAL_COLLAR_METRES, 0.),
                Vec2::splat(size),
            ),
            TownProtectedTerrain::new(Vec2::new(0., size - rear_collar), Vec2::splat(size)),
            TownProtectedTerrain::new(Vec2::ZERO, Vec2::new(size, SEAWARD_MARGIN_METRES)),
        ];
        let options = self.caves.options;
        for cave in &self.caves.caves {
            let entrance = cave.entrance.truncate();
            let approach = entrance - cave.inward * options.approach_length;
            let mouth_width = options.entrance_width * 0.5 + options.side_margin;
            let min = cave
                .minimum
                .min(entrance.min(approach) - Vec2::splat(mouth_width));
            let max = cave
                .maximum
                .max(entrance.max(approach) + Vec2::splat(mouth_width));
            areas.push(TownProtectedTerrain::new(min, max));
        }
        extend_lake_reservations(&self.river_mesh, &mut areas);
        areas
    }

    /// Grades one road network onto an exclusively owned, pristine island.
    /// All terrain meshes and interpolated fields are staged before replacement.
    ///
    /// # Errors
    /// Rejects invalid or already-applied grades, unsafe cuts, protected areas,
    /// or collision-surface refinement exceeding the vertex budget.
    pub fn apply_town_roads(&mut self, roads: &RoadNetwork) -> Result<(), String> {
        self.with_town_road_candidate(roads, |_| Ok(Some(())))?;
        Ok(())
    }

    pub(crate) fn append_pier_village_roads(&mut self, roads: &RoadNetwork) -> Result<(), String> {
        self.with_town_road_grade(roads, true, |_| Ok(Some(())))?;
        Ok(())
    }

    /// Exposes the proposed grade to a waterfront fit before accepting it.
    /// A rejected fit must leave the supplied island untouched.
    pub(crate) fn with_town_road_candidate<T>(
        &mut self,
        roads: &RoadNetwork,
        attempt: impl FnOnce(&mut Self) -> Result<Option<T>, String>,
    ) -> Result<Option<T>, String> {
        self.with_town_road_grade(roads, false, attempt)
    }

    fn with_town_road_grade<T>(
        &mut self,
        roads: &RoadNetwork,
        extend: bool,
        attempt: impl FnOnce(&mut Self) -> Result<Option<T>, String>,
    ) -> Result<Option<T>, String> {
        let Some(StagedTownRoads {
            terrain,
            lods,
            additions,
        }) = self.stage_town_roads(roads, extend)?
        else {
            return attempt(self);
        };
        let old_banks = mem::take(&mut self.river_banks);
        let old_timber = mem::take(&mut self.timber.index);
        let mut old_terrain = mem::replace(&mut self.terrain, terrain);
        let old_lods = mem::replace(&mut self.coarser_lods, lods);
        let previous_wear = &mut old_terrain.disturbed_ground;
        if !previous_wear.is_empty() {
            let previous_len = previous_wear.len();
            extend_field(previous_wear, &additions);
            for (ground, &wear) in self
                .terrain
                .disturbed_ground
                .iter_mut()
                .zip(&*previous_wear)
            {
                *ground = ground.max(wear);
            }
            previous_wear.truncate(previous_len);
        }
        let lengths = [
            self.material.values.len(),
            self.environment.values.len(),
            self.distance_to_land.len(),
            self.submerged_river_carve.len(),
        ];
        extend_field(&mut self.material.values, &additions);
        extend_field(&mut self.environment.values, &additions);
        extend_field(&mut self.distance_to_land, &additions);
        extend_field(&mut self.submerged_river_carve, &additions);

        let result = attempt(self);
        if !matches!(&result, Ok(Some(_))) {
            self.river_banks = old_banks;
            self.timber.index = old_timber;
            self.terrain = old_terrain;
            self.coarser_lods = old_lods;
            let [material, environment, shore, river] = lengths;
            self.material.values.truncate(material);
            self.environment.values.truncate(environment);
            self.distance_to_land.truncate(shore);
            self.submerged_river_carve.truncate(river);
            return result;
        }

        if let Some(decorations) = self.decorations.get_mut() {
            decorations.bushes.retain(|point| {
                let centre = point.truncate() * ISLAND_WORLD_METRES;
                !self.terrain.road_corridor_overlaps(
                    centre - SHRUB_RADIUS_METRES,
                    centre + SHRUB_RADIUS_METRES,
                )
            });
        }
        let [old_lod1, _] = old_lods;
        // Track routing needs the original terrain-wide sampling density.
        // Edge costs still use the newly graded LOD0 for all heights and surfaces.
        self.terrain.cart_track_routing_mesh = old_terrain.cart_track_routing_mesh.or_else(|| {
            Some(Mesh {
                vertices: old_lod1.vertices,
                triangles: old_lod1.triangles,
                ..Mesh::default()
            })
        });
        if let Some(mut paint) = old_terrain.footpaths {
            paint.rebind(
                self.terrain.mesh(),
                &self.terrain.triangle_index,
                &additions,
            );
            self.terrain.footpaths = Some(paint);
        }
        #[cfg(feature = "surface-atlas")]
        {
            self.surface_atlases = super::surface_atlas::SurfaceAtlasCache::default();
        }
        result
    }

    fn stage_town_roads(
        &self,
        roads: &RoadNetwork,
        extend: bool,
    ) -> Result<Option<StagedTownRoads>, String> {
        roads.validate()?;
        if roads.is_empty() {
            return Ok(None);
        }
        let Some((min, max)) = roads.bounds() else {
            return Ok(None);
        };
        if !extend && self.terrain.road_sampling_bounds.is_some() {
            return Err("road terrain has already been prepared on this island".into());
        }
        if min.min_element() <= 0. || max.max_element() >= ISLAND_WORLD_METRES {
            return Err("road grading must stay inside this island tile".into());
        }
        let corridor = CorridorIndex::new(roads, min, max);
        if extend && self.terrain.cart_tracks.is_some() {
            return Err("pier village roads must be graded before cart tracks".into());
        }
        let protected = self.town_road_protection(!extend);
        self.validate_road_corridor(&corridor, &protected)?;
        let previous = self.terrain.road_coverage.as_ref();
        if previous.is_some_and(|prior| corridor.intersects(prior)) {
            return Err("pier village roads overlap an existing road grade".into());
        }

        let GradedMesh {
            mesh,
            additions,
            disturbance,
        } = grade_mesh(self.terrain.mesh(), roads, &corridor)?;
        let preserve = |point: crate::Vec3| {
            let location = point.truncate() * ISLAND_WORLD_METRES;
            CoastalStripField::is_blend_vertex(point)
                || super::lod::is_estuary_vertex(point, &self.estuary_locks)
                || protected.iter().any(|area| {
                    let (min, max) = area.bounds();
                    location.cmpge(min).all() && location.cmple(max).all()
                })
        };
        let coverage = match previous {
            Some(prior) => corridor.merged(prior),
            None => corridor,
        };
        let index = TriangleIndex::new(&mesh);
        let lods = simplify_graded_lods(
            &mesh,
            &index,
            &self.coarser_lods,
            &self.river_mesh,
            &preserve,
            &|point| coverage.material_profile(point * ISLAND_WORLD_METRES),
            &|min, max| {
                coverage.overlaps(min * ISLAND_WORLD_METRES, max * ISLAND_WORLD_METRES, false)
            },
        );
        let bounds = [coverage.min, coverage.max].map(|point| point / ISLAND_WORLD_METRES);
        let mut terrain = Terrain::with_index(mesh, index);
        terrain.road_sampling_bounds = Some(bounds);
        terrain.harbour_sampling_bounds = self.terrain.harbour_sampling_bounds;
        terrain.road_coverage = Some(coverage);
        terrain.disturbed_ground = disturbance;

        Ok(Some(StagedTownRoads {
            terrain,
            lods,
            additions,
        }))
    }

    fn validate_road_corridor(
        &self,
        corridor: &CorridorIndex,
        protected: &[TownProtectedTerrain],
    ) -> Result<(), String> {
        if protected.iter().any(|area| {
            let (min, max) = area.bounds();
            corridor.overlaps(min, max, false)
        }) {
            return Err(
                "road grading crosses a tile seam or protected cave or lake terrain".into(),
            );
        }
        for river in &self.rivers {
            let widths = river.target_half_widths(
                self.options.river_source_width_metres,
                self.options.river_maximum_width_metres,
            );
            for (i, pair) in river.nodes.windows(2).enumerate() {
                let [a, b] = [pair[0].position, pair[1].position]
                    .map(|point| point.truncate() * ISLAND_WORLD_METRES);
                let radius = widths[i].max(widths[i + 1]);
                let margin = Vec2::splat(radius);
                let min = a.min(b) - margin;
                let max = a.max(b) + margin;
                if corridor.candidates(min, max).any(|road| {
                    road.overlaps(min, max, false)
                        && segment_distance_squared(road.start, road.end, a, b)
                            <= (road.radius + radius).powi(2)
                }) {
                    return Err("road grading crosses an existing river channel".into());
                }
            }
        }
        Ok(())
    }
}

struct StagedTownRoads {
    terrain: Terrain,
    lods: [Mesh; 2],
    additions: Vec<EdgeSplitStencil>,
}

fn extend_lake_reservations(water: &Mesh, areas: &mut Vec<TownProtectedTerrain>) {
    if !water.uv.iter().any(|uv| uv.x < -0.5) {
        return;
    }
    let adjacency = water.adjacency();
    let mut seen = vec![false; water.vertices.len()];
    let mut pending = Vec::new();
    for (vertex, uv) in water.uv.iter().enumerate() {
        if uv.x >= -0.5 || seen[vertex] {
            continue;
        }
        seen[vertex] = true;
        pending.push(vertex);
        let point = water.vertices[vertex].truncate();
        let mut min = point;
        let mut max = point;
        while let Some(next) = pending.pop() {
            let point = water.vertices[next].truncate();
            min = min.min(point);
            max = max.max(point);
            for &neighbour in &adjacency[next] {
                if !seen[neighbour] && water.uv[neighbour].x < -0.5 {
                    seen[neighbour] = true;
                    pending.push(neighbour);
                }
            }
        }
        if min.cmplt(max).all() {
            areas.push(TownProtectedTerrain::new(
                min * ISLAND_WORLD_METRES,
                max * ISLAND_WORLD_METRES,
            ));
        }
    }
}

struct GradedMesh {
    mesh: Mesh,
    additions: Vec<EdgeSplitStencil>,
    disturbance: Vec<f32>,
}

fn grade_mesh(
    source: &Mesh,
    roads: &RoadNetwork,
    corridor: &CorridorIndex,
) -> Result<GradedMesh, String> {
    // A working copy keeps the base topology available for rollback, preserves
    // the original vertex indices, and retains the source seam normals.
    let mut mesh = source.clone();
    let mut additions = Vec::new();
    loop {
        let edges = refinement_edges(&mesh, corridor);
        if edges.is_empty() {
            break;
        }
        if mesh.vertices.len() - source.vertices.len() + edges.len() > MAXIMUM_ADDED_VERTICES {
            return Err("road grading exceeded the localized refinement budget".into());
        }
        additions.extend(mesh.split_edges(&edges));
    }
    let mut disturbance = vec![0.; mesh.vertices.len()];
    for (index, point) in mesh.vertices.iter_mut().enumerate() {
        let location = point.truncate() * ISLAND_WORLD_METRES;
        if !corridor.overlaps(location, location, false) {
            continue;
        }
        let natural = point.z * ISLAND_WORLD_METRES;
        let graded = roads.terrain_support_height(location, natural, MAXIMUM_SUBGRID_RAISE_METRES);
        if roads.surface_height(location).is_some() && (natural <= 0. || graded <= 0.) {
            return Err("road pavement reaches below sea level on the native terrain".into());
        }
        if natural - graded > MAXIMUM_NATIVE_CUT_METRES {
            return Err(format!(
                "road grading exceeds the native cut limit at {:.2}, {:.2} metres",
                location.x, location.y
            ));
        }
        if natural <= 0. || graded <= 0. {
            continue;
        }
        // Paint the dry shoulder into the base ground. Excavations
        // can extend beyond that band and expose bare earth as well.
        let shoulder = (2. * corridor.material_profile(location)).min(1.);
        disturbance[index] = if natural - graded > 0.005 {
            1.
        } else {
            shoulder * shoulder * (3. - 2. * shoulder)
        };
        if (graded - natural).abs() > f32::EPSILON {
            point.z = graded / ISLAND_WORLD_METRES;
        }
    }
    mesh.calculate_normals();
    for (normal, (&position, &original)) in mesh
        .normals
        .iter_mut()
        .zip(source.vertices.iter().zip(&source.normals))
    {
        let point = position.truncate() * ISLAND_WORLD_METRES;
        let padding = Vec2::splat(SHOULDER_EDGE_METRES);
        if !corridor.overlaps(point - padding, point + padding, false) {
            *normal = original;
        }
    }
    Ok(GradedMesh {
        mesh,
        additions,
        disturbance,
    })
}

fn refinement_edges(mesh: &Mesh, corridor: &CorridorIndex) -> BTreeMap<(u32, u32), f32> {
    let mut edges = BTreeMap::new();
    for face in mesh.triangles.chunks_exact(3) {
        let [a, b, c] = [face[0], face[1], face[2]];
        let [p, q, r] =
            [a, b, c].map(|id| mesh.vertices[id as usize].truncate() * ISLAND_WORLD_METRES);
        let min = p.min(q).min(r);
        let max = p.max(q).max(r);
        if !corridor.overlaps(min, max, false) {
            continue;
        }
        let limit = corridor.refinement_limit(min, max);
        for (first, second, start, end) in [(a, b, p, q), (b, c, q, r), (c, a, r, p)] {
            if start.distance_squared(end) <= limit * limit || on_tile_edge(start, end) {
                continue;
            }
            edges.insert((first.min(second), first.max(second)), 0.5);
        }
    }
    edges
}

pub(super) fn on_tile_edge(start: Vec2, end: Vec2) -> bool {
    (start.x == 0. && end.x == 0.)
        || (start.y == 0. && end.y == 0.)
        || (start.x >= ISLAND_WORLD_METRES && end.x >= ISLAND_WORLD_METRES)
        || (start.y >= ISLAND_WORLD_METRES && end.y >= ISLAND_WORLD_METRES)
}

pub(super) fn extend_field<T>(values: &mut Vec<T>, splits: &[EdgeSplitStencil])
where
    T: Copy + Add<Output = T> + Mul<f32, Output = T>,
{
    values.reserve(splits.len());
    for split in splits {
        let [a, b] = split.edge.map(|index| index as usize);
        debug_assert_eq!(values.len(), split.vertex as usize);
        values.push(values[a] * 0.5 + values[b] * 0.5);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
struct Corridor {
    start: Vec2,
    end: Vec2,
    axis: Vec2,
    length: f32,
    radius: f32,
    core_radius: f32,
    shoulder: f32,
    joined_ends: [bool; 2],
}

impl Corridor {
    fn new(start: Vec2, end: Vec2, core_radius: f32, shoulder: f32) -> Self {
        let direction = end - start;
        Self {
            start,
            end,
            axis: direction.try_normalize().unwrap_or(Vec2::X),
            length: direction.length(),
            radius: core_radius + shoulder,
            core_radius,
            shoulder,
            joined_ends: [false; 2],
        }
    }

    fn bounds(self, radius: f32) -> (Vec2, Vec2) {
        (
            self.start.min(self.end) - Vec2::splat(radius),
            self.start.max(self.end) + Vec2::splat(radius),
        )
    }

    /// Conservative rectangle overlap against a segment capsule. The oriented
    /// bounds avoid refining an entire diagonal strip's axis-aligned box.
    fn overlaps(self, min: Vec2, max: Vec2, core: bool) -> bool {
        let radius = if core { self.core_radius } else { self.radius };
        let (road_min, road_max) = self.bounds(radius);
        if min.cmpgt(road_max).any() || max.cmplt(road_min).any() {
            return false;
        }
        let half = (max - min) * 0.5;
        let centre = (min + max) * 0.5 - self.start;
        let normal = self.axis.perp();
        let along = centre.dot(self.axis);
        let along_half = half.dot(self.axis.abs());
        let extension = if self.length > 0. {
            if core { 0. } else { self.shoulder }
        } else {
            radius
        };
        along + along_half >= -extension
            && along - along_half <= self.length + extension
            && centre.dot(normal).abs() <= radius + half.dot(normal.abs())
    }

    fn contains_core(self, min: Vec2, max: Vec2) -> bool {
        let corners = [min, Vec2::new(min.x, max.y), Vec2::new(max.x, min.y), max];
        if self.length == 0. {
            return corners
                .into_iter()
                .all(|p| p.distance_squared(self.start) <= self.core_radius.powi(2));
        }
        corners.into_iter().all(|p| {
            let offset = p - self.start;
            (0. ..=self.length).contains(&offset.dot(self.axis))
                && offset.dot(self.axis.perp()).abs() <= self.core_radius
        })
    }

    fn material_profile(self, point: Vec2) -> f32 {
        let outer_width = self
            .shoulder
            .clamp(PAVEMENT_EDGE_MIN_METRES, SHOULDER_EDGE_METRES);
        let inner_width = (outer_width * 0.5).min(self.core_radius * 0.4);
        let offset = point - self.start;
        let edge_distance = if self.length > 0. {
            let along = offset.dot(self.axis);
            // Overlap the paint where a strip meets another paved section
            // so the shared edge cannot cut a dirt stripe across it.
            let [start, end] = self
                .joined_ends
                .map(|joined| if joined { inner_width * 2. } else { 0. });
            let edges = Vec2::new(
                offset.dot(self.axis.perp()).abs() - self.core_radius,
                (-along - start).max(along - self.length - end),
            );
            edges.max(Vec2::ZERO).length() + edges.max_element().min(0.)
        } else {
            offset.length() - self.core_radius
        };
        if edge_distance >= 0. {
            0.5 * (1. - edge_distance / outer_width).clamp(0., 1.)
        } else {
            0.5 + 0.5 * (-edge_distance / inner_width).min(1.)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct CorridorIndex {
    roads: Vec<Corridor>,
    strip_count: usize,
    #[serde(skip)]
    bins: Vec<Vec<usize>>,
    min: Vec2,
    max: Vec2,
}

impl Terrain {
    /// Sample the road material profile at normalized terrain XY.
    /// 0 is natural terrain, 0.5 is the paving edge, and 1 is the paved core.
    #[must_use]
    pub fn road_coverage_at(&self, point: Vec2) -> f32 {
        self.road_coverage.as_ref().map_or(0., |corridor| {
            corridor.material_profile(point * ISLAND_WORLD_METRES)
        })
    }

    #[must_use]
    pub fn has_road_coverage(&self) -> bool {
        self.road_coverage.is_some()
    }

    pub(super) fn road_corridor_overlaps(&self, min: Vec2, max: Vec2) -> bool {
        self.road_coverage
            .as_ref()
            .is_some_and(|corridor| corridor.overlaps(min, max, false))
    }

    pub(super) fn paved_road_overlaps(&self, min: Vec2, max: Vec2) -> bool {
        self.road_coverage
            .as_ref()
            .is_some_and(|corridor| corridor.overlaps(min, max, true))
    }

    /// The original graded strips, excluding the extra surfaces covering junctions.
    pub(super) fn paved_streets(&self) -> impl Iterator<Item = ([Vec2; 2], f32, [bool; 2])> + '_ {
        self.road_coverage
            .iter()
            .flat_map(|index| &index.roads[..index.strip_count])
            .map(|street| {
                (
                    [street.start, street.end],
                    street.core_radius,
                    street.joined_ends,
                )
            })
    }

    pub(super) fn paved_footprint_overlaps(&self, quad: &[Vec2; 4], min: Vec2, max: Vec2) -> bool {
        use super::roadside_fields::geometry::{intersects_circle, overlaps};
        self.road_coverage.as_ref().is_some_and(|index| {
            index.candidates(min, max).any(|road| {
                if road.length == 0. {
                    return intersects_circle(quad, road.start, road.core_radius);
                }
                let side = road.axis.perp() * road.core_radius;
                overlaps(
                    quad,
                    &[
                        road.start + side,
                        road.end + side,
                        road.end - side,
                        road.start - side,
                    ],
                )
            })
        })
    }

    pub(super) fn paved_road_bounds(&self) -> impl Iterator<Item = (Vec2, Vec2)> + '_ {
        self.road_coverage
            .iter()
            .flat_map(|index| index.roads.iter())
            .map(|road| road.bounds(road.core_radius))
    }
}

impl CorridorIndex {
    pub(super) fn restore(self) -> Result<Self, &'static str> {
        if self.strip_count > self.roads.len()
            || !self.min.is_finite()
            || !self.max.is_finite()
            || !self.min.cmplt(self.max).all()
            || self.roads.iter().any(|road| {
                !road.start.is_finite()
                    || !road.end.is_finite()
                    || !road.axis.is_finite()
                    || !road.length.is_finite()
                    || !road.radius.is_finite()
                    || !road.core_radius.is_finite()
                    || !road.shoulder.is_finite()
            })
        {
            return Err("invalid prepared road corridors");
        }
        Ok(Self::build_index(
            self.roads,
            self.strip_count,
            self.min,
            self.max,
        ))
    }

    fn new(network: &RoadNetwork, min: Vec2, max: Vec2) -> Self {
        let mut joined = network
            .junctions
            .iter()
            .filter(|junction| junction.radius > 0.)
            .map(|junction| junction.node)
            .collect::<BTreeSet<_>>();
        // Equal-width straight sections share a node without a junction face.
        let mut endpoints = BTreeSet::new();
        joined.extend(
            network
                .strips
                .iter()
                .flat_map(|strip| [strip.start, strip.end])
                .filter(|&node| !endpoints.insert(node)),
        );
        let roads = network
            .strips
            .iter()
            .map(|strip| {
                let start = strip.stations[0].point;
                let end = strip.stations[strip.stations.len() - 1].point;
                Corridor {
                    joined_ends: [joined.contains(&strip.start), joined.contains(&strip.end)],
                    ..Corridor::new(start, end, strip.half_width, network.shoulder)
                }
            })
            .chain(
                network
                    .junctions
                    .iter()
                    .filter(|junction| junction.radius > 0.)
                    .map(|junction| {
                        let (offset, width) = junction
                            .rectangle()
                            .map_or((Vec2::ZERO, junction.radius), |(axis, half)| {
                                (axis * half.x, half.y)
                            });
                        Corridor::new(
                            junction.point - offset,
                            junction.point + offset,
                            width,
                            network.shoulder,
                        )
                    }),
            )
            .collect::<Vec<_>>();
        Self::build_index(roads, network.strips.len(), min, max)
    }

    fn merged(&self, previous: &Self) -> Self {
        let (old_strips, old_junctions) = previous.roads.split_at(previous.strip_count);
        let (new_strips, new_junctions) = self.roads.split_at(self.strip_count);
        let roads = old_strips
            .iter()
            .chain(new_strips)
            .chain(old_junctions)
            .chain(new_junctions)
            .copied()
            .collect();
        Self::build_index(
            roads,
            previous.strip_count + self.strip_count,
            self.min.min(previous.min),
            self.max.max(previous.max),
        )
    }

    fn intersects(&self, previous: &Self) -> bool {
        self.roads.iter().any(|road| {
            let (min, max) = road.bounds(road.radius);
            previous.candidates(min, max).any(|other| {
                segment_distance_squared(road.start, road.end, other.start, other.end)
                    < (road.radius + other.radius).powi(2)
            })
        })
    }

    fn build_index(roads: Vec<Corridor>, strip_count: usize, min: Vec2, max: Vec2) -> Self {
        let mut bins = vec![Vec::new(); CORRIDOR_INDEX_SIZE * CORRIDOR_INDEX_SIZE];
        for (index, road) in roads.iter().enumerate() {
            let (a, b) = road.bounds(road.radius);
            for bin in box_bins(a, b) {
                bins[bin].push(index);
            }
        }
        Self {
            roads,
            strip_count,
            bins,
            min,
            max,
        }
    }

    fn candidates(&self, min: Vec2, max: Vec2) -> impl Iterator<Item = Corridor> + '_ {
        let overlaps = !min.cmpgt(self.max).any() && !max.cmplt(self.min).any();
        overlaps
            .then(|| box_bins(min, max))
            .into_iter()
            .flatten()
            .flat_map(|bin| self.bins[bin].iter().map(|&index| self.roads[index]))
    }

    fn overlaps(&self, min: Vec2, max: Vec2, core: bool) -> bool {
        self.candidates(min, max)
            .any(|road| road.overlaps(min, max, core))
    }

    fn refinement_limit(&self, min: Vec2, max: Vec2) -> f32 {
        self.candidates(min, max)
            .filter(|road| road.overlaps(min, max, true) && !road.contains_core(min, max))
            .map(|road| {
                (road.shoulder / 4.).clamp(PAVEMENT_EDGE_MIN_METRES, PAVEMENT_EDGE_MAX_METRES)
            })
            .fold(SHOULDER_EDGE_METRES, f32::min)
    }

    fn material_profile(&self, point: Vec2) -> f32 {
        self.candidates(point, point)
            .map(|road| road.material_profile(point))
            .fold(0., f32::max)
    }
}

fn box_bins(min: Vec2, max: Vec2) -> impl Iterator<Item = usize> {
    let bin = |value| super::bin_coordinate(value / ISLAND_WORLD_METRES, CORRIDOR_INDEX_SIZE);
    let x = bin(min.x)..=bin(max.x);
    (bin(min.y)..=bin(max.y)).flat_map(move |y| x.clone().map(move |x| y * CORRIDOR_INDEX_SIZE + x))
}

pub(super) fn segment_distance_squared(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> f32 {
    let u = b - a;
    let v = d - c;
    let cross = u.perp_dot(v);
    if cross.abs() > f32::EPSILON {
        let delta = c - a;
        let range = 0.0..=1.0;
        if range.contains(&(delta.perp_dot(v) / cross))
            && range.contains(&(delta.perp_dot(u) / cross))
        {
            return 0.;
        }
    }
    let distance = |p: Vec2, start: Vec2, direction: Vec2| {
        let t = (p - start).dot(direction) / direction.length_squared().max(f32::EPSILON);
        p.distance_squared(start + direction * t.clamp(0., 1.))
    };
    distance(a, c, v)
        .min(distance(b, c, v))
        .min(distance(c, a, u))
        .min(distance(d, a, u))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ForestOptions,
        roads::{RoadEdge, RoadGradeOptions, RoadJunction, RoadStation, RoadStrip, grade_roads},
    };

    fn road(start: Vec2, end: Vec2, height: f32) -> RoadNetwork {
        RoadNetwork {
            strips: vec![RoadStrip {
                source: 0,
                start: 0,
                end: 1,
                half_width: 2.,
                stations: vec![
                    RoadStation {
                        point: start,
                        height,
                    },
                    RoadStation { point: end, height },
                ],
            }],
            junctions: Vec::new(),
            shoulder: 2.,
        }
    }

    fn fixture() -> Island {
        Island::shared_forest_fixture(ForestOptions::default())
    }

    #[test]
    fn a_rejected_waterfront_fit_restores_the_island_before_the_next_grade() {
        let mut island = fixture();
        island.terrain.disturbed_ground = vec![0.1; island.terrain.mesh.vertices.len()];
        let candidate = road(Vec2::new(645., 650.), Vec2::new(675., 650.), 39.);
        let original = island.clone();
        let rejected = island
            .with_town_road_candidate(&candidate, |staged| {
                assert!(staged.terrain.has_road_coverage());
                assert_eq!(
                    staged.material.values.len(),
                    staged.terrain.mesh.vertices.len()
                );
                Ok(None::<()>)
            })
            .unwrap();
        assert!(rejected.is_none());
        assert_eq!(island, original);

        let rejected =
            island.with_town_road_candidate::<()>(&candidate, |_| Err("unsafe harbour".into()));
        assert_eq!(rejected.unwrap_err(), "unsafe harbour");
        assert_eq!(island, original);

        let alternate = road(Vec2::new(645., 660.), Vec2::new(675., 660.), 39.);
        island.apply_town_roads(&alternate).unwrap();
        assert!(
            !island
                .terrain
                .paved_road_overlaps(Vec2::new(655., 650.), Vec2::new(655., 650.),)
        );
        assert!(
            island
                .terrain
                .paved_road_overlaps(Vec2::new(655., 660.), Vec2::new(655., 660.),)
        );
    }

    #[test]
    fn road_shoulders_expose_dirt_on_level_ground_and_in_rock_cuts() {
        for (road_height, minimum_dirt) in [(39., 0.99), (40., 0.85)] {
            let mut island = fixture();
            island.material.values.fill(crate::Vec4::X);
            island
                .apply_town_roads(&road(
                    Vec2::new(645., 650.),
                    Vec2::new(675., 650.),
                    road_height,
                ))
                .unwrap();
            let terrain = island.terrain();
            let mesh = terrain.mesh();
            let weights = island.surface_weights_for(mesh);
            let bank = (Vec2::new(660., 652.15) / ISLAND_WORLD_METRES).clamp(Vec2::ZERO, Vec2::ONE);
            assert!((0.39..0.5).contains(&terrain.road_coverage_at(bank)));
            let material = island.material.sample_surface_weights(terrain, bank, false);
            assert!(terrain.ground_disturbance_at(bank) > 0.85);
            assert_eq!(
                terrain.ground_disturbance_at(Vec2::new(660., 630.) / ISLAND_WORLD_METRES),
                0.
            );
            assert!(
                material.x > minimum_dirt && material.y < 0.01,
                "{material} at {road_height} m"
            );
            assert_eq!(terrain.footpath_coverage_at(bank), 0.);
            assert_eq!(weights[0], crate::Vec4::ZERO);

            island
                .material
                .values
                .fill(crate::Vec4::new(0.3, 0.9, 0., 0.));
            let grass_bank = island
                .material
                .sample_surface_weights(island.terrain(), bank, false);
            assert!(
                (0.49..0.56).contains(&grass_bank.y),
                "{grass_bank} at {road_height} m"
            );
        }
    }

    #[test]
    fn a_junction_does_not_add_a_gravel_stripe_across_the_road() {
        let mut route = road(Vec2::new(652., 650.), Vec2::new(680., 650.), 39.);
        route.junctions.push(RoadJunction {
            node: 0,
            point: Vec2::new(650., 650.),
            height: 39.,
            radius: 2.,
            square_axis: Some(Vec2::X),
            rectangle_half_extents: None,
        });
        let (min, max) = route.bounds().unwrap();
        let corridor = CorridorIndex::new(&route, min, max);
        for x in [651.6, 651.8, 652., 652.2] {
            assert!(corridor.material_profile(Vec2::new(x, 650.)) > 0.99);
        }
        assert!((corridor.material_profile(Vec2::new(652., 652.)) - 0.5).abs() < 0.001);
    }

    #[test]
    fn straight_sections_share_paving_across_their_common_endpoint() {
        let nodes = [
            Vec2::new(630., 650.),
            Vec2::new(650., 650.),
            Vec2::new(680., 650.),
        ];
        let route = grade_roads(
            &nodes,
            &[
                RoadEdge {
                    start: 0,
                    end: 1,
                    half_width: 2.,
                },
                RoadEdge {
                    start: 1,
                    end: 2,
                    half_width: 2.,
                },
            ],
            RoadGradeOptions {
                min_height: 1.,
                max_grade: 0.22,
                max_cut: 3.,
                shoulder: 2.,
                sample_spacing: 1.,
            },
            |_| Some(39.),
        );
        assert_eq!(route.strips.len(), 2);
        assert!(route.junctions.is_empty());
        let (min, max) = route.bounds().unwrap();
        let corridor = CorridorIndex::new(&route, min, max);
        for x in [649.6, 649.8, 650., 650.2, 650.4] {
            assert_eq!(corridor.material_profile(Vec2::new(x, 650.)), 1., "at {x}");
            assert_eq!(corridor.material_profile(Vec2::new(x, 651.5)), 1., "at {x}");
            assert_eq!(corridor.material_profile(Vec2::new(x, 652.)), 0.5, "at {x}");
        }
        assert_eq!(
            corridor.material_profile(nodes[0]),
            0.5,
            "actual end of the road"
        );
    }

    #[test]
    fn a_road_inside_coarse_faces_refines_collision_and_render_meshes() {
        let mut island = fixture();
        let old_vertex_count = island.terrain().vertex_count();
        let original_routing_triangles = island.coarser_lods[0].triangles.clone();
        let route = road(Vec2::new(645., 646.), Vec2::new(674., 648.), 39.);
        let station = route.strips[0].stations[0]
            .point
            .lerp(route.strips[0].stations[1].point, 0.6);
        let direction = (route.strips[0].stations[1].point - route.strips[0].stations[0].point)
            .normalize()
            .perp();
        let far = Vec2::new(732., 741.) / ISLAND_WORLD_METRES;
        let old_height = island.terrain().sample_height_map(far.x, far.y);

        island.apply_town_roads(&route).unwrap();
        let vertex_count = island.terrain().vertex_count();
        assert!(vertex_count > old_vertex_count);
        assert_eq!(island.material.values.len(), vertex_count);
        assert_eq!(island.environment.values.len(), vertex_count);
        assert_eq!(island.distance_to_land.len(), vertex_count);
        assert_eq!(island.submerged_river_carve.len(), vertex_count);
        assert!((island.terrain().sample_height_map(far.x, far.y) - old_height).abs() < 1.0e-7);
        let fine = island.terrain();
        assert_eq!(
            fine.cart_track_routing_mesh.as_ref().unwrap().triangles,
            original_routing_triangles
        );
        let render_surfaces = island.coarser_lods.clone().map(Terrain::new);
        assert!(render_surfaces[0].mesh.triangles.len() < fine.mesh.triangles.len());
        assert!(render_surfaces[1].mesh.triangles.len() <= render_surfaces[0].mesh.triangles.len());
        for offset in [-1.99, -1.5, 0., 1.5, 1.99, 3., 4.5] {
            let location = station + direction * offset;
            let point = location / ISLAND_WORLD_METRES;
            let expected = route.graded_height(location, 40.);
            let hit = fine.sample_accurate_surface(point).unwrap().position.z;
            assert!((hit * ISLAND_WORLD_METRES - expected).abs() < 0.07);
            assert!((fine.sample_height_map(point.x, point.y) - hit).abs() < 1.0e-6);
            assert!((fine.sample(point.x, point.y) - hit).abs() < 1.0e-6);
            let environment = island.environment.sample(fine, point);
            assert!(environment.length() < 1.0e-6);
            if offset.abs() <= 1.5 {
                assert!(fine.road_coverage_at(point) > 0.98, "road core at {offset}");
            }
            if offset > 4. {
                assert!(fine.road_coverage_at(point) < 0.02, "unaltered ground");
            }
            for surface in &render_surfaces {
                let value = surface.sample_accurate_surface(point).unwrap();
                let error = (value.position.z - hit).abs() * ISLAND_WORLD_METRES;
                assert!(
                    error < 0.0002,
                    "render height error of {error} m at {offset} m"
                );
            }
        }
        // Unity interpolates the road weights sampled at exported vertices.
        let displayed_paving = |surface: &Terrain, point| {
            surface
                .triangle_index
                .candidates(point)
                .iter()
                .find_map(|&face| {
                    let start = face as usize * 3;
                    let paving = [start, start + 1, start + 2].map(|index| {
                        let vertex = surface.mesh.triangles[index] as usize;
                        let xy = surface.vertices()[vertex].truncate();
                        xy.extend(fine.road_coverage_at(xy))
                    });
                    super::super::sampling::precise_height(point, paving)
                })
                .unwrap()
        };
        for (offset, expected) in [(1.8, 0.75), (2., 0.5), (2.4, 0.25), (2.85, 0.)] {
            let point = (station + direction * offset) / ISLAND_WORLD_METRES;
            let profile = fine.road_coverage_at(point);
            assert!(
                (profile - expected).abs() < 0.001,
                "profile at {offset}: {profile}"
            );
            for surface in &render_surfaces {
                assert!(
                    (displayed_paving(surface, point) - displayed_paving(fine, point)).abs()
                        < 0.001,
                    "rendered pavement at {offset} m differs from LOD0"
                );
            }
        }
        assert!(island.apply_town_roads(&route).is_err());
        assert_eq!(
            island
                .save("graded-island-should-never-be-created.snapshot")
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::InvalidInput
        );
    }

    #[test]
    fn stair_approach_paints_existing_vertices_without_changing_the_road() {
        let mut island = fixture();
        let road = road(Vec2::new(645., 650.), Vec2::new(675., 650.), 39.);
        island.apply_town_roads(&road).unwrap();
        let vertex_count = island.terrain().vertices().len();
        let triangle_count = island.terrain().mesh().triangles.len();
        let foot = crate::TownStairFoot {
            position: [660., 656.],
            house: [660., 660.],
        };
        let foundation = crate::DecorationClearance {
            centre: foot.house,
            half_extents: [2., 3.],
            yaw: 0.,
        };
        let count = island.paint_town_footpaths(&[foot], &[foundation]).unwrap();
        assert!(
            count >= 2,
            "a path must connect a stair-side vertex to a road-edge vertex"
        );
        let terrain = island.terrain();
        assert_eq!(terrain.vertices().len(), vertex_count);
        assert_eq!(terrain.mesh().triangles.len(), triangle_count);
        let point = |x, y| Vec2::new(x, y) / ISLAND_WORLD_METRES;
        assert_eq!(terrain.road_coverage_at(point(660., 650.)), 1.);
        assert_eq!(terrain.footpath_coverage_at(point(660., 645.)), 0.);
        let painted_gravel = terrain.vertices().iter().any(|vertex| {
            let xy = vertex.truncate();
            let metres = xy * ISLAND_WORLD_METRES;
            metres.y > 652.5
                && metres.distance(Vec2::from_array(foot.position)) <= 6.
                && terrain.road_coverage_at(xy) < 0.3
                && terrain.footpath_coverage_at(xy) > 0.98
        });
        assert!(
            painted_gravel,
            "a marked vertex must use the gravel material"
        );
    }

    #[test]
    fn rejecting_tile_seams_and_excessive_cut_keeps_the_pristine_island() {
        let mut island = fixture();
        let before = island.clone();
        let tile_seam = road(Vec2::new(26., 646.), Vec2::new(26., 660.), 39.);
        let excessive_cut = road(Vec2::new(645., 646.), Vec2::new(674., 648.), 5.);
        assert!(
            island
                .apply_town_roads(&tile_seam)
                .unwrap_err()
                .contains("tile seam")
        );
        assert!(
            island
                .apply_town_roads(&excessive_cut)
                .unwrap_err()
                .contains("cut limit")
        );
        assert!(island == before);
    }
}
