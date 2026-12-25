//! Staged earthworks for coastal quays, berths and approach channels.

mod quay;

use quay::QuayGrade;
use std::collections::BTreeMap;

use super::{
    Island, Terrain, TriangleIndex,
    coastal_strip::CoastalStripField,
    generation::graph_distances,
    lod::simplify_graded_lods,
    road_grade::{extend_field, on_tile_edge},
};
use crate::{
    ISLAND_WORLD_METRES, Mesh, Vec2,
    mesh::EdgeSplitStencil,
    piers::{DredgedChannel, HarbourPlan, PierBasin, PierLayout},
};

const MAX_EDGE_METRES: f32 = 2.0;
const MAX_ADDED_VERTICES: usize = 40_000;
const MAX_CHANNEL_CUT_METRES: f32 = 6.5;
const MAX_CHANNEL_CUT_CUBIC_METRES: f64 = 30_000.0;

type BedSounding<'a> = dyn Fn(Vec2) -> Option<f32> + 'a;

struct Excavation<'a> {
    quay: QuayGrade,
    basin: Option<(&'a HarbourPlan, [Vec2; 2])>,
    channel: Option<(&'a DredgedChannel, [Vec2; 2])>,
    pier_basin: Option<(PierBasin, [Vec2; 2])>,
}

impl<'a> Excavation<'a> {
    fn new(
        layout: PierLayout,
        basin: Option<&'a HarbourPlan>,
        channel: Option<&'a DredgedChannel>,
        pier_basin: Option<PierBasin>,
    ) -> Self {
        Self {
            quay: QuayGrade::new(layout),
            basin: basin.map(|plan| (plan, plan.excavation_bounds())),
            channel: channel.and_then(|plan| plan.excavation_bounds().map(|bounds| (plan, bounds))),
            pier_basin: pier_basin.map(|plan| (plan, plan.excavation_bounds())),
        }
    }

    fn bounds(&self) -> impl Iterator<Item = [Vec2; 2]> {
        [
            Some(self.quay.bounds),
            self.basin.map(|(_, bounds)| bounds),
            self.channel.map(|(_, bounds)| bounds),
            self.pier_basin.map(|(_, bounds)| bounds),
        ]
        .into_iter()
        .flatten()
    }

    fn overlaps(&self, min: Vec2, max: Vec2, padding: f32) -> bool {
        overlaps(padded(self.quay.bounds, padding), min, max)
            || self
                .basin
                .is_some_and(|(_, bounds)| overlaps(padded(bounds, padding), min, max))
            || self
                .pier_basin
                .is_some_and(|(_, bounds)| overlaps(padded(bounds, padding), min, max))
            || self.channel.is_some_and(|(channel, bounds)| {
                overlaps(padded(bounds, padding), min, max)
                    && channel.excavation_overlaps(min, max, padding)
            })
    }
}

impl Island {
    /// Locally refines the resident mesh and cuts the planned navigable basin.
    /// Prepare the basin after any town roads and before exporting terrain or cart tracks.
    #[cfg(test)]
    fn excavate_harbour(&mut self, plan: HarbourPlan) -> Result<(), String> {
        self.excavate_harbour_channel(plan, None, |_| Some(()))?;
        Ok(())
    }

    /// Certify the harbour and its optional approach against one staged collision mesh.
    pub(crate) fn excavate_harbour_channel<T>(
        &mut self,
        plan: HarbourPlan,
        channel: Option<&DredgedChannel>,
        validate: impl FnOnce(&BedSounding<'_>) -> Option<T>,
    ) -> Result<Option<T>, String> {
        self.prepare_dredged_bed(plan.layout, Some(plan), channel, None, validate)
    }

    /// Certify a pier channel, including any local berth and turning-area cuts.
    pub(crate) fn excavate_pier_channel<T>(
        &mut self,
        layout: PierLayout,
        channel: &DredgedChannel,
        basin: Option<PierBasin>,
        validate: impl FnOnce(&BedSounding<'_>) -> Option<T>,
    ) -> Result<Option<T>, String> {
        self.prepare_dredged_bed(layout, None, Some(channel), basin, validate)
    }

    /// A naturally deep berth still needs the quay cut and a level road join.
    pub(crate) fn prepare_natural_quay<T>(
        &mut self,
        layout: PierLayout,
        validate: impl FnOnce(&BedSounding<'_>) -> Option<T>,
    ) -> Result<Option<T>, String> {
        self.prepare_dredged_bed(layout, None, None, None, validate)
    }

    fn prepare_dredged_bed<T>(
        &mut self,
        layout: PierLayout,
        basin: Option<HarbourPlan>,
        channel: Option<&DredgedChannel>,
        pier_basin: Option<PierBasin>,
        validate: impl FnOnce(&BedSounding<'_>) -> Option<T>,
    ) -> Result<Option<T>, String> {
        let validate = |terrain: &Terrain| {
            let sample = |point| {
                terrain
                    .sample_accurate_surface(point / ISLAND_WORLD_METRES)
                    .map(|hit| hit.position.z * ISLAND_WORLD_METRES)
            };
            if channel.is_some_and(|channel| !channel.certify(&sample)) {
                return None;
            }
            validate(&sample)
        };

        if self.harbour.is_some() || self.terrain.harbour_sampling_bounds.is_some() {
            return if self.harbour == basin {
                Ok(validate(&self.terrain))
            } else {
                Err("a different harbour has already been prepared on this island".into())
            };
        }
        if self.terrain.has_cart_tracks() {
            return Err("harbour excavation must precede cart-track preparation".into());
        }

        let _timer = crate::profiling::StageTimer::new("terrain.excavate_harbour");
        let excavation = Excavation::new(layout, basin.as_ref(), channel, pier_basin);
        if excavation.bounds().any(|[min, max]| {
            !min.is_finite()
                || !max.is_finite()
                || !min.cmplt(max).all()
                || min.min_element() <= 0.0
                || max.max_element() >= ISLAND_WORLD_METRES
        }) {
            return Err("harbour excavation must stay inside this island tile".into());
        }

        // Keep the working topology detached until the final soundings are accepted.
        let (mut mesh, splits) = refine_bed(self.terrain.mesh(), &excavation)?;
        let working = cut_bed(&mut mesh, &excavation, self)?.then(|| {
            let index = TriangleIndex::new(&mesh);
            (Terrain::with_index(mesh, index), splits)
        });

        let soundings = working
            .as_ref()
            .map_or(&self.terrain, |(terrain, _)| terrain);
        let Some(result) = validate(soundings) else {
            return Ok(None);
        };
        if let Some((terrain, splits)) = working {
            self.install_dredged_bed(terrain, &splits, &excavation);
        }
        self.harbour = basin;
        Ok(Some(result))
    }

    fn install_dredged_bed(
        &mut self,
        terrain: Terrain,
        splits: &[EdgeSplitStencil],
        excavation: &Excavation<'_>,
    ) {
        let Terrain {
            mut mesh,
            triangle_index: index,
            ..
        } = terrain;
        mesh.calculate_normals();
        for ((normal, point), &previous) in mesh
            .normals
            .iter_mut()
            .zip(&mesh.vertices)
            .zip(&self.terrain.mesh().normals)
        {
            let xy = point.truncate() * ISLAND_WORLD_METRES;
            if CoastalStripField::is_pinned(*point) || !excavation.overlaps(xy, xy, MAX_EDGE_METRES)
            {
                *normal = previous;
            }
        }

        let protected = self.town_protected_terrain();
        let lods = simplify_graded_lods(
            &mesh,
            &index,
            &self.coarser_lods,
            &self.river_mesh,
            &|point| {
                let xy = point.truncate() * ISLAND_WORLD_METRES;
                CoastalStripField::is_blend_vertex(point)
                    || super::lod::is_estuary_vertex(point, &self.estuary_locks)
                    || protected.iter().any(|area| {
                        contains([Vec2::from_array(area.min), Vec2::from_array(area.max)], xy)
                    })
            },
            &|point| self.terrain.road_coverage_at(point),
            &|min, max| {
                let [min, max] = [min, max].map(|xy| xy * ISLAND_WORLD_METRES);
                excavation.overlaps(min, max, MAX_EDGE_METRES)
                    || self.terrain.road_corridor_overlaps(min, max)
            },
        );
        let land = mesh
            .vertices
            .iter()
            .map(|vertex| vertex.z >= 0.0)
            .collect::<Vec<_>>();
        let new_shore_distances = graph_distances(&mesh, &mesh.adjacency(), &land);

        extend_field(&mut self.material.values, splits);
        extend_field(&mut self.environment.values, splits);
        extend_field(&mut self.submerged_river_carve, splits);
        if !self.terrain.disturbed_ground.is_empty() {
            extend_field(&mut self.terrain.disturbed_ground, splits);
        }
        if let Some(footpaths) = &mut self.terrain.footpaths {
            footpaths.rebind(&mesh, &index, splits);
        }
        extend_field(&mut self.distance_to_land, splits);
        self.update_harbour_shore_distances(&mesh, excavation, new_shore_distances);
        self.terrain.harbour_sampling_bounds = excavation
            .bounds()
            .reduce(|[min, max], [next_min, next_max]| [min.min(next_min), max.max(next_max)])
            .map(|bounds| padded(bounds, MAX_EDGE_METRES).map(|p| p / ISLAND_WORLD_METRES));
        self.river_banks = super::river_banks::RiverBankCache::default();
        self.timber.index.take();
        self.terrain.wildlife_coast = super::wildlife_coast::CoastCache::default();
        self.terrain.mesh = mesh;
        self.terrain.triangle_index = index;
        self.coarser_lods = lods;
        #[cfg(feature = "surface-atlas")]
        {
            self.surface_atlases = super::surface_atlas::SurfaceAtlasCache::default();
        }
    }

    fn update_harbour_shore_distances(
        &mut self,
        mesh: &Mesh,
        excavation: &Excavation<'_>,
        distances: Vec<f32>,
    ) {
        // Keep the neighbouring tiles' seam distances. Beyond the mask's
        // distance range a path through this basin cannot affect its value.
        let reach = crate::sea_mask::LAND_DISTANCE_RANGE_METRES;
        for ((previous, &point), distance) in self
            .distance_to_land
            .iter_mut()
            .zip(&mesh.vertices)
            .zip(distances)
        {
            let xy = point.truncate() * ISLAND_WORLD_METRES;
            if !CoastalStripField::is_pinned(point) && excavation.overlaps(xy, xy, reach) {
                *previous = distance;
            }
        }
    }
}

fn refine_bed(
    source: &Mesh,
    excavation: &Excavation<'_>,
) -> Result<(Mesh, Vec<EdgeSplitStencil>), String> {
    let mut mesh = source.clone();
    let mut splits = Vec::new();
    loop {
        let edges = refinement_edges(&mesh, excavation, MAX_ADDED_VERTICES - splits.len())?;
        if edges.is_empty() {
            return Ok((mesh, splits));
        }
        splits.extend(mesh.split_edges(&edges));
    }
}

fn refinement_edges(
    mesh: &Mesh,
    excavation: &Excavation<'_>,
    budget: usize,
) -> Result<BTreeMap<(u32, u32), f32>, String> {
    let mut edges = BTreeMap::new();
    for face in mesh.triangles.chunks_exact(3) {
        let indices = [face[0], face[1], face[2]];
        let points = indices.map(|id| mesh.vertices[id as usize].truncate() * ISLAND_WORLD_METRES);
        let [first, second, third] = points;
        if !excavation.overlaps(
            first.min(second).min(third),
            first.max(second).max(third),
            MAX_EDGE_METRES,
        ) {
            continue;
        }
        for [from, to] in [[0, 1], [1, 2], [2, 0]] {
            let [start, end] = [points[from], points[to]];
            if start.distance_squared(end) > MAX_EDGE_METRES.powi(2) && !on_tile_edge(start, end) {
                let [first, second] = [indices[from], indices[to]];
                edges.insert((first.min(second), first.max(second)), 0.5);
                if edges.len() > budget {
                    return Err(
                        "harbour excavation exceeded the localized refinement budget".into(),
                    );
                }
            }
        }
    }
    Ok(edges)
}

fn cut_bed(mesh: &mut Mesh, excavation: &Excavation<'_>, island: &Island) -> Result<bool, String> {
    let mut changed = false;
    let mut extra_cuts = (excavation.channel.is_some() || excavation.pier_basin.is_some())
        .then(|| vec![0.0; mesh.vertices.len()]);
    for (index, vertex) in mesh.vertices.iter_mut().enumerate() {
        let xy = vertex.truncate() * ISLAND_WORLD_METRES;
        let previous = vertex.z * ISLAND_WORLD_METRES;
        let basin_bed = excavation
            .basin
            .filter(|&(_, bounds)| contains(bounds, xy))
            .map_or(previous, |(plan, _)| plan.bed_height(xy, previous));
        let channel_bed = excavation
            .channel
            .filter(|&(_, bounds)| contains(bounds, xy))
            .map_or(previous, |(channel, _)| channel.bed_height(xy, previous));
        let pier_bed = excavation
            .pier_basin
            .filter(|&(_, bounds)| contains(bounds, xy))
            .map_or(previous, |(plan, _)| plan.bed_height(xy, previous));
        if !basin_bed.is_finite() || !channel_bed.is_finite() || !pier_bed.is_finite() {
            return Err("harbour excavation produced an invalid depth".into());
        }
        let supplementary_bed = channel_bed.min(pier_bed);
        let dredged = basin_bed.min(supplementary_bed);
        let mut graded = excavation.quay.grade(xy, previous);
        if dredged < previous {
            // A channel can wrap behind a narrow spit. Never fill it in to
            // support the yard, even if it passes through the landward taper.
            graded = graded.min(dredged);
        }
        if (graded - previous).abs() < f32::EPSILON {
            continue;
        }
        if !graded.is_finite() || CoastalStripField::is_pinned(*vertex) {
            return Err("invalid harbour grade or tile seam crossing".into());
        }
        if island.terrain.paved_road_overlaps(xy, xy)
            && (dredged < previous || !excavation.quay.road_join(xy))
        {
            return Err("harbour excavation crosses an existing paved road".into());
        }
        if let Some(cuts) = &mut extra_cuts {
            if previous - supplementary_bed > MAX_CHANNEL_CUT_METRES + 0.001 {
                return Err("harbour channel exceeded the maximum cut depth".into());
            }
            cuts[index] = basin_bed - dredged;
        }
        vertex.z = graded / ISLAND_WORLD_METRES;
        changed = true;
    }
    if let Some(cuts) = extra_cuts {
        check_supplementary_cut(mesh, &cuts, island)?;
    }
    Ok(changed)
}

fn check_supplementary_cut(mesh: &Mesh, cuts: &[f32], island: &Island) -> Result<(), String> {
    let protected = island.town_protected_terrain();
    let mut volume = 0.0;
    for face in mesh.triangles.chunks_exact(3) {
        let ids = [face[0], face[1], face[2]].map(|id| id as usize);
        let mean_cut = ids.map(|id| f64::from(cuts[id])).iter().sum::<f64>() / 3.0;
        if mean_cut <= 0.0 {
            continue;
        }
        let [a, b, c] = ids.map(|id| mesh.vertices[id].truncate() * ISLAND_WORLD_METRES);
        let [min, max] = [a.min(b).min(c), a.max(b).max(c)];
        if island.terrain.paved_road_overlaps(min, max)
            || protected.iter().any(|area| {
                overlaps(
                    [Vec2::from_array(area.min), Vec2::from_array(area.max)],
                    min,
                    max,
                )
            })
        {
            return Err("harbour channel excavation crosses protected terrain".into());
        }
        let area = (b - a).as_dvec2().perp_dot((c - a).as_dvec2()).abs() * 0.5;
        volume += area * mean_cut;
        if volume > MAX_CHANNEL_CUT_CUBIC_METRES {
            return Err("harbour channel exceeded the excavation volume budget".into());
        }
    }
    Ok(())
}

fn padded([min, max]: [Vec2; 2], metres: f32) -> [Vec2; 2] {
    [min - metres, max + metres]
}

fn contains([min, max]: [Vec2; 2], point: Vec2) -> bool {
    point.cmpge(min).all() && point.cmple(max).all()
}

fn overlaps([min, max]: [Vec2; 2], area_min: Vec2, area_max: Vec2) -> bool {
    area_min.cmple(max).all() && area_max.cmpge(min).all()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        DecorationClearance, ForestOptions, Vec4,
        piers::{
            find_coastal_harbour_with_works, plan_channel,
            quay::{BACK, FRONT, HALF_WIDTH},
        },
        roads::{RoadNetwork, RoadStation, RoadStrip},
    };

    impl Island {
        pub(crate) fn shallow_harbour_fixture() -> Self {
            Self::harbour_fixture(|y| ((y - 650.0) * 0.09).max(-9.0))
        }

        fn harbour_fixture(height_at: impl Fn(f32) -> f32) -> Self {
            const INTERVALS: u32 = 40;
            let mut island = Island::shared_forest_fixture(ForestOptions::default());
            let mut mesh = Mesh::default();
            for y in 0..=INTERVALS {
                let height = height_at(y as f32 * 50.0);
                for x in 0..=INTERVALS {
                    let point = Vec2::new(x as f32, y as f32) / INTERVALS as f32;
                    mesh.vertices
                        .push(point.extend(height / ISLAND_WORLD_METRES));
                    mesh.uv.push(point);
                    if x > 0 && y > 0 {
                        let i = y * (INTERVALS + 1) + x;
                        let j = i - INTERVALS - 1;
                        mesh.triangles.extend([j - 1, j, i, j - 1, i, i - 1]);
                    }
                }
            }
            mesh.calculate_normals();
            let count = mesh.vertices.len();
            island.coarser_lods = [mesh.clone(), mesh.clone()];
            island.terrain = Terrain::new(mesh);
            island.material.values = vec![Vec4::X; count];
            island.environment.values = vec![Vec2::ZERO; count];
            island.distance_to_land = island
                .terrain
                .mesh()
                .vertices
                .iter()
                .map(|p| (650.0 / ISLAND_WORLD_METRES - p.y).max(0.0))
                .collect();
            island.submerged_river_carve = island
                .terrain
                .mesh()
                .vertices
                .iter()
                .map(|p| if p.x <= 0.3 { 0.25 } else { 0.0 })
                .collect();
            island
        }
    }

    fn survey_fixture_basin(x: f32, terrain: &Terrain) -> HarbourPlan {
        find_coastal_harbour_with_works(
            x,
            0.0,
            [Vec2::splat(2.0), Vec2::splat(ISLAND_WORLD_METRES - 2.0)],
            &|xy| {
                terrain
                    .sample_accurate_surface(xy / ISLAND_WORLD_METRES)
                    .map(|hit| hit.position.z * ISLAND_WORLD_METRES)
            },
            &|_| true,
            &|_| true,
            |plan, _| Some(plan),
        )
        .expect("harbour fits the shallow synthetic coast")
    }

    #[test]
    fn rotated_quay_clears_paving_meets_the_road_and_exposes_its_front_to_sea() {
        let mut island = Island::shallow_harbour_fixture();
        let mut layout = survey_fixture_basin(1_000., island.terrain()).layout;
        layout.axis = Vec2::new(0.6, -0.8);
        let at = |x, y| layout.shore + layout.axis * x + layout.axis.perp() * y;

        assert!(island.quay_site_clear(layout, &[]));
        let blocker = DecorationClearance {
            centre: at(BACK + 1., HALF_WIDTH - 1.).to_array(),
            half_extents: [1., 2.],
            yaw: 0.2,
        };
        assert!(!island.quay_site_clear(layout, &[blocker]));
        island.river_mesh = Mesh {
            vertices: [at(-8., 15.), at(-7., 15.), at(-7., 18.)]
                .map(|p| p.extend(1.) / ISLAND_WORLD_METRES)
                .to_vec(),
            triangles: vec![0, 1, 2],
            ..Mesh::default()
        };
        assert!(!island.quay_site_clear(layout, &[]));
        island.river_mesh = Mesh::default();
        island
            .prepare_natural_quay(layout, |_| Some(()))
            .unwrap()
            .unwrap();

        for mesh in [
            island.terrain.mesh(),
            island.lod(1).unwrap(),
            island.lod(2).unwrap(),
        ] {
            let index = TriangleIndex::new(mesh);
            let height = |x, y| {
                let (z, _) = super::super::sampling::mesh_surface(
                    mesh,
                    &index,
                    at(x, y) / ISLAND_WORLD_METRES,
                    true,
                );
                z * ISLAND_WORLD_METRES
            };
            for across in [-HALF_WIDTH, -8., 0., 8., HALF_WIDTH] {
                assert!(height(FRONT, across) < -0.7);
                assert!((height(BACK, across) - layout.deck_height + 0.08).abs() < 0.001);
                for x in [BACK, -18., -12., -6., 0., FRONT] {
                    assert!(height(x, across) <= layout.deck_height - 0.079);
                }
            }
        }
    }

    #[test]
    fn natural_quay_joins_a_paved_road_without_lowering_the_rest_of_the_street() {
        let mut island = Island::shallow_harbour_fixture();
        let layout = survey_fixture_basin(1_000., island.terrain()).layout;
        let landing = layout.quay_road().truncate();
        let road_end = landing - layout.axis * 30.;
        let roads = RoadNetwork {
            strips: vec![RoadStrip {
                source: 0,
                start: 0,
                end: 1,
                half_width: 2.,
                stations: vec![
                    RoadStation {
                        point: landing,
                        height: layout.deck_height,
                    },
                    RoadStation {
                        point: road_end,
                        height: (road_end.y - 650.) * 0.09,
                    },
                ],
            }],
            junctions: Vec::new(),
            shoulder: 2.,
        };
        island.apply_town_roads(&roads).unwrap();
        // A road terminating inside the warehouse, rather than at its gate,
        // must reject the candidate without committing the staged grade.
        let blocked = PierLayout {
            shore: layout.shore - layout.axis * 8.,
            ..layout
        };
        let original = island.terrain.clone();
        assert!(island.prepare_natural_quay(blocked, |_| Some(())).is_err());
        assert_eq!(island.terrain, original);

        let before = island
            .terrain
            .sample_accurate_surface(road_end / ISLAND_WORLD_METRES)
            .unwrap()
            .position
            .z;
        island
            .prepare_natural_quay(layout, |sample| {
                assert!((sample(landing)? - layout.deck_height + 0.08).abs() < 0.001);
                assert!((sample(road_end)? - before * ISLAND_WORLD_METRES).abs() < 0.001);
                Some(())
            })
            .unwrap()
            .unwrap();
        assert!(
            island
                .terrain
                .paved_road_overlaps(landing - 0.01, landing + 0.01)
        );
    }

    #[test]
    fn rejected_soundings_leave_the_resident_mesh_and_sidecars_intact() {
        let mut island = Island::shallow_harbour_fixture();
        let plan = survey_fixture_basin(1_000.0, island.terrain());
        let berth = plan.layout.berth.position.truncate();
        let original = island.terrain.clone();
        let before = original
            .sample_accurate_surface(berth / ISLAND_WORLD_METRES)
            .unwrap()
            .position
            .z
            * ISLAND_WORLD_METRES;
        let result = island
            .excavate_harbour_channel(plan, None, |height| {
                let staged = height(berth).unwrap();
                assert!(staged < before - 0.5);
                assert!(staged <= -plan.layout.berth.min_depth);
                None::<()>
            })
            .unwrap();
        assert_eq!(result, None);
        assert_eq!(island.terrain, original);
        assert_eq!(island.lod(1), Some(original.mesh()));
        assert_eq!(island.lod(2), Some(original.mesh()));
        assert_eq!(island.material.values.len(), original.vertex_count());
        assert_eq!(island.distance_to_land.len(), original.vertex_count());
        assert!(island.harbour.is_none());
    }

    #[test]
    fn channel_cuts_a_wet_shelf_into_the_resident_mesh_and_both_lods() {
        let mut island = Island::harbour_fixture(|y| {
            if (275.0..=325.0).contains(&y) {
                -3.0
            } else {
                ((y - 650.0) * 0.09).max(-9.0)
            }
        });
        let bounds = [Vec2::ZERO, Vec2::splat(ISLAND_WORLD_METRES)];
        let start = Vec2::new(1000.0, 400.0);
        let channel = plan_channel(
            start,
            -Vec2::Y,
            0.0,
            bounds,
            &|point| {
                island
                    .terrain()
                    .sample_accurate_surface(point / ISLAND_WORLD_METRES)
                    .map(|hit| hit.position.z * ISLAND_WORLD_METRES)
            },
            &|point| point.y > 30.0,
        )
        .expect("a shallow shelf can be cut without touching the seaward seam");
        assert!(channel.excavation_bounds().is_some());

        let centre = Vec2::new(start.x, 300.0);
        let outside = (centre + Vec2::X * 80.0) / ISLAND_WORLD_METRES;
        let outside_before = island.terrain.sample_height_map(outside.x, outside.y);
        let sea_edge = Vec2::new(centre.x / ISLAND_WORLD_METRES, 0.0);
        let edge_before = island.terrain.sample_height_map(sea_edge.x, sea_edge.y);
        let layout = survey_fixture_basin(1_000.0, island.terrain()).layout;
        let bed = island
            .excavate_pier_channel(layout, &channel, None, |sample| sample(centre))
            .unwrap()
            .expect("the refined route has safe depth");
        assert!(bed <= -5.0);
        assert_eq!(
            island
                .terrain
                .sample_height_map(outside.x, outside.y)
                .to_bits(),
            outside_before.to_bits()
        );
        assert_eq!(
            island
                .terrain
                .sample_height_map(sea_edge.x, sea_edge.y)
                .to_bits(),
            edge_before.to_bits()
        );

        for lod in [1, 2] {
            let mesh = island.lod(lod).unwrap();
            let index = TriangleIndex::new(mesh);
            let (height, _) = super::super::sampling::mesh_surface(
                mesh,
                &index,
                centre / ISLAND_WORLD_METRES,
                true,
            );
            assert!(
                (height * ISLAND_WORLD_METRES - bed).abs() < 0.001,
                "LOD {lod}"
            );
        }
    }

    #[test]
    fn excavation_reaches_accurate_collision_and_render_lods_and_suppresses_waves() {
        let mut island = Island::shallow_harbour_fixture();
        let plan = survey_fixture_basin(1_000.0, island.terrain());
        let another_plan = survey_fixture_basin(1_300.0, island.terrain());
        let berth = plan.layout.berth.position.truncate() / ISLAND_WORLD_METRES;
        let before = island.terrain().sample_height_map(berth.x, berth.y);
        let seam = Vec2::new(0.0, berth.y);
        let seam_before = island.terrain().sample_normal(seam.x, seam.y);
        island.excavate_harbour(plan).unwrap();

        let final_height = island
            .terrain()
            .sample_accurate_surface(berth)
            .unwrap()
            .position
            .z;
        assert!(before - final_height > 0.5 / ISLAND_WORLD_METRES);
        assert!(final_height <= -plan.layout.berth.min_depth / ISLAND_WORLD_METRES);
        assert!((island.terrain().sample_height_map(berth.x, berth.y) - final_height).abs() < 1e-7);
        let ship = plan.layout.berth;
        for along in [-ship.length * 0.5, 0.0, ship.length * 0.5] {
            for across in [-ship.width * 0.5, 0.0, ship.width * 0.5] {
                let point =
                    ship.position.truncate() + ship.heading * along + ship.heading.perp() * across;
                let hit = island
                    .terrain()
                    .sample_accurate_surface(point / ISLAND_WORLD_METRES)
                    .unwrap();
                assert!(hit.position.z * ISLAND_WORLD_METRES <= -ship.min_depth);
            }
        }
        for lod in [1, 2] {
            let mesh = island.lod(lod).unwrap();
            let index = TriangleIndex::new(mesh);
            let (height, _) = super::super::sampling::mesh_surface(mesh, &index, berth, true);
            assert!((height - final_height).abs() < 1e-7, "LOD {lod} at berth");
        }
        assert_eq!(island.terrain().sample_normal(seam.x, seam.y), seam_before);
        assert!(island.material.values.iter().all(|&value| value == Vec4::X));

        let dimension = 256;
        let mask = island.sea_mask(dimension, dimension).unwrap();
        let blue_at = |xy: Vec2| {
            let pixel = (xy * dimension as f32).as_uvec2();
            let offset = ((pixel.y * dimension + pixel.x) * 4) as usize;
            mask.rgba()[offset + 2]
        };
        assert!(blue_at(berth) >= 240, "sheltered ship berth");
        assert_eq!(
            blue_at(Vec2::new(0.15, berth.y)),
            64,
            "existing river suppression"
        );
        assert_eq!(blue_at(Vec2::new(0.85, berth.y)), 0, "open coast");

        let vertex_count = island.terrain().vertex_count();
        island.excavate_harbour(plan).unwrap();
        assert!(island.excavate_harbour(another_plan).is_err());
        assert_eq!(island.terrain().vertex_count(), vertex_count);
        assert_eq!(island.harbour, Some(plan));
    }
}
