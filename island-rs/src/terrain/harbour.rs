//! Local seabed earthworks for the starting harbour.

use std::collections::BTreeMap;

use super::{
    Island, Terrain, TriangleIndex,
    coastal_strip::CoastalStripField,
    generation::graph_distances,
    lod::simplify_graded_lods,
    road_grade::{extend_field, on_tile_edge},
};
use crate::{ISLAND_WORLD_METRES, Mesh, Vec2, mesh::EdgeSplitStencil, piers::HarbourPlan};

const MAX_EDGE_METRES: f32 = 2.0;
const MAX_ADDED_VERTICES: usize = 40_000;

impl Island {
    /// Locally refines the resident mesh and cuts the planned navigable basin.
    /// Prepare the basin after any town roads and before exporting terrain or cart tracks.
    pub(crate) fn excavate_harbour(&mut self, plan: HarbourPlan) -> Result<(), String> {
        if let Some(previous) = self.harbour {
            return if previous == plan {
                Ok(())
            } else {
                Err("a different harbour has already been prepared on this island".into())
            };
        }
        if self.terrain.has_cart_tracks() {
            return Err("harbour excavation must precede cart-track preparation".into());
        }

        let _timer = crate::profiling::StageTimer::new("terrain.excavate_harbour");
        let bounds = plan.excavation_bounds();
        let [min, max] = bounds;
        if !min.is_finite()
            || !max.is_finite()
            || !min.cmplt(max).all()
            || min.min_element() <= 0.0
            || max.max_element() >= ISLAND_WORLD_METRES
        {
            return Err("harbour excavation must stay inside this island tile".into());
        }

        // Refine against a working copy so a budget or road conflict leaves
        // the current collision surface and its sidecars intact.
        let (mut mesh, splits) = refine_basin(self.terrain.mesh(), bounds)?;
        let changed = cut_bed(&mut mesh, &plan, bounds, &self.terrain)?;
        if !changed {
            self.harbour = Some(plan);
            return Ok(());
        }

        let precision_bounds = padded(bounds, MAX_EDGE_METRES);
        mesh.calculate_normals();
        for ((normal, point), &previous) in mesh
            .normals
            .iter_mut()
            .zip(&mesh.vertices)
            .zip(&self.terrain.mesh().normals)
        {
            let xy = point.truncate() * ISLAND_WORLD_METRES;
            if !contains(precision_bounds, xy) || CoastalStripField::is_pinned(*point) {
                *normal = previous;
            }
        }

        let protected = self.town_protected_terrain();
        let index = TriangleIndex::new(&mesh);
        let lods = simplify_graded_lods(
            &mesh,
            &index,
            &self.coarser_lods,
            &self.river_mesh,
            &|point| {
                let xy = point.truncate() * ISLAND_WORLD_METRES;
                CoastalStripField::is_blend_vertex(point)
                    || protected.iter().any(|area| {
                        contains([Vec2::from_array(area.min), Vec2::from_array(area.max)], xy)
                    })
            },
            &|point| self.terrain.road_coverage_at(point),
            &|min, max| {
                let [min, max] = [min, max].map(|xy| xy * ISLAND_WORLD_METRES);
                overlaps(bounds, min, max) || self.terrain.road_corridor_overlaps(min, max)
            },
        );
        let land = mesh
            .vertices
            .iter()
            .map(|vertex| vertex.z >= 0.0)
            .collect::<Vec<_>>();
        let new_shore_distances = graph_distances(&mesh, &mesh.adjacency(), &land);

        extend_field(&mut self.material.values, &splits);
        extend_field(&mut self.environment.values, &splits);
        extend_field(&mut self.submerged_river_carve, &splits);
        if !self.terrain.disturbed_ground.is_empty() {
            extend_field(&mut self.terrain.disturbed_ground, &splits);
        }
        if let Some(footpaths) = &mut self.terrain.footpaths {
            footpaths.rebind(&mesh, &index, &splits);
        }
        extend_field(&mut self.distance_to_land, &splits);
        self.update_harbour_shore_distances(&mesh, bounds, new_shore_distances);
        self.terrain.harbour_sampling_bounds =
            Some(precision_bounds.map(|p| p / ISLAND_WORLD_METRES));
        self.terrain.mesh = mesh;
        self.terrain.triangle_index = index;
        self.coarser_lods = lods;
        self.harbour = Some(plan);
        #[cfg(feature = "surface-atlas")]
        {
            self.surface_atlases = super::surface_atlas::SurfaceAtlasCache::default();
        }
        Ok(())
    }

    fn update_harbour_shore_distances(
        &mut self,
        mesh: &Mesh,
        bounds: [Vec2; 2],
        distances: Vec<f32>,
    ) {
        // Keep the neighbouring tiles' seam distances. Beyond the mask's
        // distance range a path through this basin cannot affect its value.
        let shore_bounds = padded(bounds, crate::sea_mask::LAND_DISTANCE_RANGE_METRES);
        for ((previous, &point), distance) in self
            .distance_to_land
            .iter_mut()
            .zip(&mesh.vertices)
            .zip(distances)
        {
            if !CoastalStripField::is_pinned(point)
                && contains(shore_bounds, point.truncate() * ISLAND_WORLD_METRES)
            {
                *previous = distance;
            }
        }
    }
}

fn refine_basin(source: &Mesh, bounds: [Vec2; 2]) -> Result<(Mesh, Vec<EdgeSplitStencil>), String> {
    let mut mesh = source.clone();
    let mut splits = Vec::new();
    loop {
        let edges = refinement_edges(&mesh, bounds);
        if edges.is_empty() {
            return Ok((mesh, splits));
        }
        if splits.len() + edges.len() > MAX_ADDED_VERTICES {
            return Err("harbour excavation exceeded the localized refinement budget".into());
        }
        splits.extend(mesh.split_edges(&edges));
    }
}

fn refinement_edges(mesh: &Mesh, bounds: [Vec2; 2]) -> BTreeMap<(u32, u32), f32> {
    let mut edges = BTreeMap::new();
    for face in mesh.triangles.chunks_exact(3) {
        let indices = [face[0], face[1], face[2]];
        let points = indices.map(|id| mesh.vertices[id as usize].truncate() * ISLAND_WORLD_METRES);
        let [first, second, third] = points;
        if !overlaps(
            bounds,
            first.min(second).min(third),
            first.max(second).max(third),
        ) {
            continue;
        }
        for [from, to] in [[0, 1], [1, 2], [2, 0]] {
            let [start, end] = [points[from], points[to]];
            if start.distance_squared(end) > MAX_EDGE_METRES.powi(2) && !on_tile_edge(start, end) {
                let [first, second] = [indices[from], indices[to]];
                edges.insert((first.min(second), first.max(second)), 0.5);
            }
        }
    }
    edges
}

fn cut_bed(
    mesh: &mut Mesh,
    plan: &HarbourPlan,
    bounds: [Vec2; 2],
    terrain: &Terrain,
) -> Result<bool, String> {
    let mut changed = false;
    for vertex in &mut mesh.vertices {
        let xy = vertex.truncate() * ISLAND_WORLD_METRES;
        if !contains(bounds, xy) {
            continue;
        }
        let previous = vertex.z * ISLAND_WORLD_METRES;
        let cut = plan.bed_height(xy, previous);
        if !cut.is_finite() {
            return Err("harbour excavation produced an invalid depth".into());
        }
        if cut >= previous {
            continue;
        }
        if terrain.paved_road_overlaps(xy, xy) {
            return Err("harbour excavation crosses paved terrain".into());
        }
        vertex.z = cut / ISLAND_WORLD_METRES;
        changed = true;
    }
    Ok(changed)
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
    use crate::{ForestOptions, Vec4, piers::find_coastal_harbour};

    impl Island {
        pub(crate) fn shallow_harbour_fixture() -> Self {
            const INTERVALS: u32 = 40;
            let mut island = Island::shared_forest_fixture(ForestOptions::default());
            let mut mesh = Mesh::default();
            for y in 0..=INTERVALS {
                let height = ((y as f32 * 50.0 - 650.0) * 0.09).max(-9.0);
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

    #[test]
    fn excavation_reaches_accurate_collision_and_render_lods_and_suppresses_waves() {
        let mut island = Island::shallow_harbour_fixture();
        let cutter = |x, terrain: &Terrain| {
            find_coastal_harbour(
                x,
                0.0,
                [Vec2::splat(2.0), Vec2::splat(ISLAND_WORLD_METRES - 2.0)],
                &|xy| {
                    terrain
                        .sample_accurate_surface(xy / ISLAND_WORLD_METRES)
                        .map(|hit| hit.position.z * ISLAND_WORLD_METRES)
                },
                &|_| true,
                Some,
            )
            .expect("harbour fits the shallow synthetic coast")
        };
        let plan = cutter(1_000.0, island.terrain());
        let another_plan = cutter(1_300.0, island.terrain());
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
