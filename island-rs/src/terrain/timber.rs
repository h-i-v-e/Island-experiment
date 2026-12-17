//! Dry, walkable timber access points derived from the final standing forest.
use super::{
    ISLAND_WORLD_METRES, Island, TriangleIndex, Vec2, Vec3, forest_edge_shrubs::intersects_water,
    road_grade::segment_distance_squared, spatial_bins::SpatialBins,
};
use crate::{DecorationClearance, forest::ForestTrunkCollider};
use std::sync::OnceLock;

const FOOTPRINT: f32 = 0.55;
const MINIMUM_HEIGHT: f32 = 0.30 / ISLAND_WORLD_METRES;
const MINIMUM_UP: f32 = 0.819_152; // cos(35°)
const MAX_ROOT_RISE: f32 = 2.0 / ISLAND_WORLD_METRES;
const DIAGONAL: f32 = std::f32::consts::FRAC_1_SQRT_2;
const DIRECTIONS: [Vec2; 8] = [
    Vec2::X,
    Vec2::NEG_X,
    Vec2::Y,
    Vec2::NEG_Y,
    Vec2::new(DIAGONAL, DIAGONAL),
    Vec2::new(-DIAGONAL, DIAGONAL),
    Vec2::new(DIAGONAL, -DIAGONAL),
    Vec2::new(-DIAGONAL, -DIAGONAL),
];

#[derive(Debug, Default)]
pub(super) struct TimberCache {
    pub(super) index: OnceLock<TimberIndex>,
    pub(super) clearances: Vec<DecorationClearance>,
}

impl TimberCache {
    pub(super) fn record_clearances(&mut self, clearances: &[DecorationClearance]) {
        self.index.take();
        self.clearances.extend_from_slice(clearances);
    }
}

// Retain the settlement footprint on a runtime clone. Positions are derived
// from that clone's forest and terrain when its own worker requests them.
impl Clone for TimberCache {
    fn clone(&self) -> Self {
        Self {
            index: OnceLock::new(),
            clearances: self.clearances.clone(),
        }
    }
}

impl PartialEq for TimberCache {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[derive(Debug)]
pub(super) struct TimberIndex {
    divisions: u32,
    points: Vec<TimberPoint>,
}

#[derive(Debug)]
struct TimberPoint {
    tile: u32,
    position: Vec3,
}

impl Island {
    /// Build on a worker after final grading, settlement clearance and tree planting.
    /// The first preparation fixes the resident island's LOD0 grid.
    #[must_use]
    pub fn prepare_timber(&self, divisions: u32) -> bool {
        if !(1..=256).contains(&divisions) {
            return false;
        }
        let index = self
            .timber
            .index
            .get_or_init(|| TimberIndex::build(self, divisions));
        index.divisions == divisions
    }

    /// Nearest valid standing point beside a tree in a single row-major LOD0
    /// tile, in normalized native XY / Z-up coordinates. Pending data misses.
    #[must_use]
    pub fn nearest_timber(&self, divisions: u32, tile: u32, origin: Vec3) -> Option<Vec3> {
        let index = self.timber.index.get()?;
        if divisions != index.divisions || tile >= divisions * divisions || !origin.is_finite() {
            return None;
        }
        let first = index.points.partition_point(|point| point.tile < tile);
        let origin = origin.truncate();
        let mut nearest = None;
        let mut nearest_distance = f32::INFINITY;
        for point in index.points[first..]
            .iter()
            .take_while(|point| point.tile == tile)
        {
            let distance = point.position.truncate().distance_squared(origin);
            if distance < nearest_distance {
                nearest_distance = distance;
                nearest = Some(point.position);
            }
        }
        nearest
    }
}

impl TimberIndex {
    fn build(island: &Island, divisions: u32) -> Self {
        let mut points = Vec::with_capacity(island.forest.trees.len());
        if !island.forest.trees.is_empty() {
            let surface = TimberSurface {
                island,
                water: (!island.river_mesh.triangles.is_empty())
                    .then(|| TriangleIndex::new(&island.river_mesh)),
                obstacles: timber_obstacles(island),
            };
            for (tree, collider) in island
                .forest
                .trees
                .iter()
                .zip(island.forest.trunk_colliders())
            {
                if let Ok(collider) = collider
                    && let Some(point) =
                        surface.landing(divisions, tree.anchor, tree.terrain_vertex, collider)
                {
                    points.push(point);
                }
            }
            points.sort_unstable_by_key(|point| point.tile);
            points.shrink_to_fit();
        }
        Self { divisions, points }
    }
}

#[allow(clippy::cast_precision_loss)] // The grid dimension is at most 256.
fn tile_at(point: Vec2, divisions: u32) -> Option<u32> {
    if !point.is_finite() || point.min_element() < 0.0 || point.max_element() >= 1.0 {
        return None;
    }
    let tile = (point * divisions as f32).as_uvec2();
    Some(tile.y * divisions + tile.x)
}

struct TimberSurface<'a> {
    island: &'a Island,
    water: Option<TriangleIndex>,
    obstacles: SpatialBins<Obstacle>,
}

impl TimberSurface<'_> {
    fn landing(
        &self,
        divisions: u32,
        root: Vec3,
        terrain_vertex: u32,
        trunk: ForestTrunkCollider,
    ) -> Option<TimberPoint> {
        let tile = tile_at(root.truncate(), divisions)?;
        let centre = root.truncate() * ISLAND_WORLD_METRES;
        let root_drift = trunk.bottom.truncate().distance(root.truncate());
        let setback =
            ((root_drift + trunk.radius) * ISLAND_WORLD_METRES + FOOTPRINT + 0.3).max(1.25);
        let first = (terrain_vertex as usize) % DIRECTIONS.len();
        let (earlier, later) = DIRECTIONS.split_at(first);
        later.iter().chain(earlier).find_map(|&direction| {
            let point = centre + direction * setback;
            if tile_at(point / ISLAND_WORLD_METRES, divisions) != Some(tile) {
                return None;
            }
            let position = self.fit(point, root.z)?;
            (tile_at(position.truncate(), divisions) == Some(tile))
                .then_some(TimberPoint { tile, position })
        })
    }

    fn fit(&self, point: Vec2, root_height: f32) -> Option<Vec3> {
        if self
            .obstacles
            .nearby(point, point)
            .any(|obstacle| obstacle.blocks(point))
            || self
                .island
                .terrain
                .road_corridor_overlaps(point - FOOTPRINT, point + FOOTPRINT)
            || self.water.as_ref().is_some_and(|water| {
                intersects_water(&self.island.river_mesh, water, point, FOOTPRINT)
            })
        {
            return None;
        }
        let ground = self.ground(point)?;
        if (ground.z - root_height).abs() > MAX_ROOT_RISE
            || self
                .island
                .caves
                .excludes(ground * ISLAND_WORLD_METRES, FOOTPRINT)
        {
            return None;
        }
        DIRECTIONS[..4]
            .iter()
            .all(|&direction| self.ground(point + direction * FOOTPRINT).is_some())
            .then_some(ground)
    }

    fn ground(&self, point: Vec2) -> Option<Vec3> {
        let hit = self
            .island
            .terrain
            .sample_accurate_surface(point / ISLAND_WORLD_METRES)?;
        (hit.position.z >= MINIMUM_HEIGHT && hit.normal.z >= MINIMUM_UP).then_some(hit.position)
    }
}

enum Obstacle {
    Feature { start: Vec2, end: Vec2, radius: f32 },
    Settlement(DecorationClearance),
}

impl Obstacle {
    fn blocks(&self, point: Vec2) -> bool {
        match *self {
            Self::Feature { start, end, radius } => {
                segment_distance_squared(point, point, start, end) <= radius * radius
            }
            Self::Settlement(area) => area.intersects_circle(point, FOOTPRINT),
        }
    }
}

fn timber_obstacles(island: &Island) -> SpatialBins<Obstacle> {
    let mut bins = SpatialBins::new();
    let metres = |p: Vec3| p.truncate() * ISLAND_WORLD_METRES;
    let mut add_feature = |start: Vec3, end: Vec3, radius: f32| {
        let (start, end) = (metres(start), metres(end));
        let radius = radius * ISLAND_WORLD_METRES + FOOTPRINT;
        bins.insert(
            start.min(end) - radius,
            start.max(end) + radius,
            Obstacle::Feature { start, end, radius },
        );
    };
    for trunk in island.forest.trunk_colliders().filter_map(Result::ok) {
        // Only the standing-height portion of a leaning trunk blocks access.
        let rise = (trunk.top.z - trunk.bottom.z) * ISLAND_WORLD_METRES;
        let end = trunk.bottom.lerp(trunk.top, 2.5 / rise.max(2.5));
        add_feature(trunk.bottom, end, trunk.radius);
    }
    for log in &island.forest.logs {
        let collider = log.collider();
        add_feature(collider.bottom, collider.top, collider.radius);
    }
    if let Some(decorations) = island.decorations.get() {
        for sphere in &decorations.boulders {
            let centre = sphere.truncate();
            add_feature(centre, centre, sphere.w);
        }
    }
    for &area in &island.timber.clearances {
        let centre = Vec2::from_array(area.centre);
        let axis = Vec2::from_angle(area.yaw);
        let reach = axis.abs() * area.half_extents[0]
            + axis.perp().abs() * area.half_extents[1]
            + FOOTPRINT;
        bins.insert(centre - reach, centre + reach, Obstacle::Settlement(area));
    }
    bins
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ForestOptions, Mesh, Terrain};

    fn forest_fixture() -> Island {
        Island::shared_forest_fixture(ForestOptions {
            noise_threshold: 0.0,
            prototype_count: 1,
            ..ForestOptions::default()
        })
    }

    #[test]
    fn indexes_clear_ground_beside_live_trees_in_their_own_tile() {
        let island = forest_fixture();
        let divisions = 64;
        assert!(island.nearest_timber(divisions, 0, Vec3::ZERO).is_none());
        assert!(!island.prepare_timber(0));
        assert!(!island.prepare_timber(257));
        assert!(island.prepare_timber(divisions));
        assert!(island.prepare_timber(divisions));
        assert!(!island.prepare_timber(8));
        assert!(island.nearest_timber(divisions, 0, Vec3::ZERO).is_none());
        assert!(
            island
                .nearest_timber(divisions, divisions * divisions, Vec3::ZERO)
                .is_none()
        );

        let index = island.timber.index.get().unwrap();
        let point = &index.points[index.points.len() / 2];
        assert_eq!(
            island.nearest_timber(divisions, point.tile, point.position),
            Some(point.position)
        );
        assert!(
            island
                .nearest_timber(8, point.tile, point.position)
                .is_none()
        );
        assert!(
            island
                .nearest_timber(divisions, point.tile, Vec3::NAN)
                .is_none()
        );
        let obstacles = timber_obstacles(&island);
        assert!(index.points.len() <= island.forest.placements().len());
        for point in &index.points {
            assert_eq!(
                tile_at(point.position.truncate(), divisions),
                Some(point.tile)
            );
            let ground = island
                .terrain
                .sample_accurate_surface(point.position.truncate())
                .unwrap();
            assert!(point.position.abs_diff_eq(ground.position, 1e-6));
            let xy = point.position.truncate() * ISLAND_WORLD_METRES;
            assert!(!obstacles.nearby(xy, xy).any(|obstacle| obstacle.blocks(xy)));
            assert!(island.forest.placements().iter().any(|tree| {
                tile_at(tree.anchor.truncate(), divisions) == Some(point.tile)
                    && tree.anchor.truncate().distance(point.position.truncate())
                        * ISLAND_WORLD_METRES
                        < 4.0
            }));
        }
    }

    #[test]
    fn settlement_clearance_invalidates_points_and_removes_timber_owners() {
        let mut island = forest_fixture();
        let divisions = 64;
        assert!(island.prepare_timber(divisions));
        let original = &island.timber.index.get().unwrap().points;
        assert!(!original.is_empty());
        let cleared = &original[original.len() / 2];
        let (tile, position) = (cleared.tile, cleared.position);
        let clearance = DecorationClearance {
            centre: (position.truncate() * ISLAND_WORLD_METRES).to_array(),
            half_extents: [2.0, 2.0],
            yaw: 0.39,
        };
        island.clear_decorations(&[clearance]).unwrap();
        assert!(island.nearest_timber(divisions, tile, position).is_none());
        assert!(island.prepare_timber(divisions));
        let remaining = &island.timber.index.get().unwrap().points;
        assert!(!remaining.is_empty());
        assert!(remaining.iter().all(|point| {
            !clearance.intersects_circle(point.position.truncate() * ISLAND_WORLD_METRES, FOOTPRINT)
        }));
        let entire_forest = DecorationClearance {
            centre: [700.0, 700.0],
            half_extents: [200.0, 200.0],
            yaw: 0.0,
        };
        assert!(
            island
                .clear_decorations(&[entire_forest])
                .unwrap()
                .trees_removed
                > 0
        );
        assert!(island.prepare_timber(divisions));
        assert!(island.timber.index.get().unwrap().points.is_empty());
    }

    #[test]
    fn river_water_and_submerged_terrain_never_supply_landings() {
        let mut island = forest_fixture();
        let mut flooded_terrain = island.terrain.mesh().clone();
        for point in &mut flooded_terrain.vertices {
            point.z = -0.01;
        }
        let terrain = Terrain::new(flooded_terrain);
        let river = Mesh {
            vertices: vec![
                Vec3::new(0.25, 0.25, 0.03),
                Vec3::new(0.50, 0.25, 0.03),
                Vec3::new(0.25, 0.50, 0.03),
                Vec3::new(0.50, 0.50, 0.03),
            ],
            triangles: vec![0, 1, 2, 1, 3, 2],
            ..Mesh::default()
        };
        island.river_mesh = river;
        assert!(island.prepare_timber(64));
        assert!(island.timber.index.get().unwrap().points.is_empty());

        island.timber.index.take();
        island.river_mesh = Mesh::default();
        island.terrain = terrain;
        assert!(island.prepare_timber(64));
        assert!(island.timber.index.get().unwrap().points.is_empty());
    }
}
