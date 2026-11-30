//! Inland water held at the lowest sea-connected spill on the radial terrain.
use super::{
    Drainage, RiverSegment, drainage,
    graph::{SurfaceGraph, arc, solid_angle},
};
use crate::{DVec3, PlanetMesh};
use std::{cmp::Ordering, collections::BinaryHeap, iter::successors};

// Island's 1 m depth, 12 m river run and 500 m² area on a 2 km reference
// world. Planet's terrain and river profiles use normalized distances.
const MINIMUM_DEPTH: f64 = 0.0005;
const MINIMUM_RIVER_RUN: f64 = 0.006;
const MINIMUM_AREA: f64 = 0.000_125;

#[derive(Debug, Default)]
pub(super) struct Lakes {
    pub(super) lakes: Vec<Lake>,
    pub(super) vertex_lake: Vec<Option<usize>>,
}

/// An inland lake held at its lowest sea-connected spill.
#[derive(Debug, PartialEq)]
pub struct Lake {
    /// Water elevation relative to the original planet radius.
    pub level: f64,
    /// The terrain vertex at the start of the lake's outlet river.
    pub outlet: usize,
    route: Vec<usize>,
}

impl Lakes {
    pub(super) fn basin(&self, vertex: usize) -> Option<usize> {
        self.vertex_lake.get(vertex).copied().flatten()
    }

    pub(super) fn lake_level(&self, vertex: usize) -> Option<f64> {
        self.basin(vertex).map(|lake| self.lakes[lake].level)
    }

    pub(super) fn level(&self, vertex: usize) -> Option<f64> {
        self.lake_level(vertex).or_else(|| {
            self.lakes
                .iter()
                .find(|lake| lake.outlet == vertex)
                .map(|lake| lake.level)
        })
    }

    pub(super) fn permits_receiver(&self, from: usize, to: usize) -> bool {
        self.basin(from)
            .is_none_or(|lake| self.basin(to) == Some(lake) || self.lakes[lake].outlet == to)
    }

    /// Stage receiver changes and verify every spill before replacing the
    /// original drainage. Wet vertices retain their geometric elevations.
    pub(super) fn connect(
        &self,
        graph: &SurfaceGraph,
        heights: &[f64],
        drainage: &mut Drainage,
    ) -> bool {
        if self.lakes.is_empty() {
            return true;
        }
        let mut escape = None;
        let routing = self
            .preferred_receivers(graph, heights, &drainage.receivers, &mut escape)
            .and_then(|receivers| self.certify(receivers, heights))
            .or_else(|| {
                // Individually sound old tails may conflict once lakes share
                // a spill. In that case use one consistent escape forest.
                let escape = escape.get_or_insert_with(|| EscapeRoutes::new(graph, heights, self));
                self.escape_receivers(graph, heights, &drainage.receivers, escape)
                    .and_then(|receivers| self.certify(receivers, heights))
            });
        let Some((receivers, order)) = routing else {
            return false;
        };
        drainage.replace_receivers(receivers, order, graph, heights);
        true
    }

    fn preferred_receivers(
        &self,
        graph: &SurfaceGraph,
        heights: &[f64],
        original: &[Option<usize>],
        escape: &mut Option<EscapeRoutes>,
    ) -> Option<Vec<Option<usize>>> {
        let mut receivers = original.to_vec();
        self.route_interiors(graph, &mut receivers)?;
        let mut committed = vec![false; heights.len()];
        let mut alternatives = Vec::new();
        let mut tail = Vec::new();
        for lake in &self.lakes {
            if self.keep_dry_tail(lake, graph, heights, original, &mut tail) {
                for &vertex in &tail {
                    committed[vertex] = true;
                }
            } else {
                alternatives.push(lake);
            }
        }
        // Refinement can split the original spill edges. Recompute the
        // certificate on the current graph only if the old one cannot bind.
        for lake in alternatives {
            if lake.route.windows(2).all(|edge| {
                graph.neighbours[edge[0]].contains(&edge[1])
                    && self.level(edge[0]).unwrap_or(0.0).max(heights[edge[0]]) <= lake.level
            }) {
                self.apply_tail(
                    lake.route.iter().copied(),
                    heights,
                    &mut receivers,
                    &mut committed,
                )?;
            } else {
                let routes = escape.get_or_insert_with(|| EscapeRoutes::new(graph, heights, self));
                self.apply_tail(routes.tail(lake)?, heights, &mut receivers, &mut committed)?;
            }
        }
        Some(receivers)
    }

    fn escape_receivers(
        &self,
        graph: &SurfaceGraph,
        heights: &[f64],
        original: &[Option<usize>],
        escape: &EscapeRoutes,
    ) -> Option<Vec<Option<usize>>> {
        let mut receivers = original.to_vec();
        self.route_interiors(graph, &mut receivers)?;
        let mut committed = vec![false; heights.len()];
        for lake in &self.lakes {
            self.apply_tail(escape.tail(lake)?, heights, &mut receivers, &mut committed)?;
        }
        Some(receivers)
    }

    fn certify(
        &self,
        receivers: Vec<Option<usize>>,
        heights: &[f64],
    ) -> Option<(Vec<Option<usize>>, Vec<usize>)> {
        let order = drainage::try_parent_order(&receivers)?;
        let mut spill_heads = vec![f64::INFINITY; heights.len()];
        for &vertex in &order {
            if let Some(next) = receivers[vertex] {
                let height = self
                    .level(vertex)
                    .map_or(heights[vertex], |level| level.max(heights[vertex]));
                spill_heads[vertex] = spill_heads[next].max(height);
            } else if heights[vertex] < 0.0 && self.level(vertex).is_none() {
                spill_heads[vertex] = 0.0;
            }
        }
        if self
            .lakes
            .iter()
            .any(|lake| spill_heads[lake.outlet] > lake.level)
        {
            return None;
        }
        Some((receivers, order))
    }

    fn route_interiors(&self, graph: &SurfaceGraph, receivers: &mut [Option<usize>]) -> Option<()> {
        let mut remaining = 0;
        for (receiver, basin) in receivers.iter_mut().zip(&self.vertex_lake) {
            if basin.is_some() {
                *receiver = None;
                remaining += 1;
            }
        }
        let mut vertices = Vec::new();
        for (id, lake) in self.lakes.iter().enumerate() {
            if self.basin(lake.outlet).is_some() {
                return None;
            }
            vertices.clear();
            vertices.push(lake.outlet);
            let mut cursor = 0;
            while let Some(&vertex) = vertices.get(cursor) {
                cursor += 1;
                for &next in &graph.neighbours[vertex] {
                    if self.basin(next) == Some(id) && receivers[next].is_none() {
                        receivers[next] = Some(vertex);
                        vertices.push(next);
                        remaining -= 1;
                    }
                }
            }
            if vertices.len() == 1 {
                return None;
            }
        }
        (remaining == 0).then_some(())
    }

    fn keep_dry_tail(
        &self,
        lake: &Lake,
        graph: &SurfaceGraph,
        heights: &[f64],
        receivers: &[Option<usize>],
        tail: &mut Vec<usize>,
    ) -> bool {
        tail.clear();
        let route = successors(Some(lake.outlet), |&vertex| receivers[vertex]);
        for vertex in route.take(heights.len()) {
            if heights[vertex] > lake.level
                || self.basin(vertex).is_some()
                || self.level(vertex).is_some_and(|level| level > lake.level)
            {
                break;
            }
            tail.push(vertex);
            match receivers[vertex] {
                Some(next) if graph.neighbours[vertex].contains(&next) => {}
                None => return heights[vertex] < 0.0 && self.level(vertex).is_none(),
                Some(_) => break,
            }
        }
        false
    }

    fn apply_tail(
        &self,
        mut route: impl Iterator<Item = usize>,
        heights: &[f64],
        receivers: &mut [Option<usize>],
        committed: &mut [bool],
    ) -> Option<()> {
        let mut vertex = route.next()?;
        for next in route {
            if committed[vertex] || self.basin(vertex).is_some() {
                return Some(());
            }
            receivers[vertex] = Some(next);
            committed[vertex] = true;
            vertex = next;
        }
        (committed[vertex]
            || self.basin(vertex).is_some()
            || (heights[vertex] < 0.0 && self.level(vertex).is_none()))
        .then_some(())
    }

    /// Refinement retains vertex identities and may add sites inside the same
    /// wet contour. Sample the original bed, before carving opens the spill.
    pub(super) fn update_membership(&mut self, graph: &SurfaceGraph, heights: &[f64]) {
        if self.lakes.is_empty() {
            return;
        }
        self.vertex_lake.resize(heights.len(), None);
        let mut outlets = vec![false; heights.len()];
        for lake in &self.lakes {
            outlets[lake.outlet] = true;
        }
        let mut pending = Vec::new();
        for (vertex, (basin, &height)) in self.vertex_lake.iter_mut().zip(heights).enumerate() {
            if let Some(lake) = basin {
                if height < self.lakes[*lake].level {
                    pending.push((vertex, *lake));
                } else {
                    *basin = None;
                }
            }
        }
        while let Some((vertex, lake)) = pending.pop() {
            for &next in &graph.neighbours[vertex] {
                if self.vertex_lake[next].is_none()
                    && !outlets[next]
                    && heights[next] >= 0.0
                    && heights[next] < self.lakes[lake].level
                {
                    self.vertex_lake[next] = Some(lake);
                    pending.push((next, lake));
                }
            }
        }
    }
}

struct Candidate {
    anchor: usize,
    level: f64,
    area: f64,
    has_river: bool,
}

pub(super) fn detect(
    mesh: &PlanetMesh,
    graph: &SurfaceGraph,
    heights: &[f64],
    drainage: &Drainage,
    rivers: &[RiverSegment],
) -> Lakes {
    if rivers.is_empty() || !heights.iter().any(|&height| height < 0.0) {
        return Lakes::default();
    }
    let escape = EscapeRoutes::new(graph, heights, &Lakes::default());
    let mut membership = vec![None; heights.len()];
    let mut candidates = Vec::new();
    let mut pending = Vec::new();
    for river in rivers {
        let anchor = river.from;
        let level = escape.levels[anchor];
        if membership[anchor].is_some()
            || !level.is_finite()
            || level <= 0.0
            || level - heights[anchor] < MINIMUM_DEPTH
        {
            continue;
        }
        let lake = candidates.len();
        membership[anchor] = Some(lake);
        pending.push(anchor);
        while let Some(vertex) = pending.pop() {
            for &next in &graph.neighbours[vertex] {
                if membership[next].is_none() && heights[next] >= 0.0 && heights[next] < level {
                    membership[next] = Some(lake);
                    pending.push(next);
                }
            }
        }
        candidates.push(Candidate {
            anchor,
            level,
            area: 0.0,
            has_river: false,
        });
    }
    if candidates.is_empty() {
        return Lakes::default();
    }
    river_runs(mesh, drainage, rivers, &membership, &mut candidates);
    basin_areas(mesh, heights, &membership, &mut candidates);
    let mut lakes = Vec::new();
    let mut route_budget = heights.len().saturating_mul(2);
    let accepted: Vec<_> = candidates
        .into_iter()
        .map(|basin| {
            if basin.area < MINIMUM_AREA {
                return None;
            }
            let route = escape.overflow(basin.anchor, &membership, heights, &mut route_budget)?;
            let lake = lakes.len();
            lakes.push(Lake {
                outlet: route[0],
                level: basin.level,
                route,
            });
            Some(lake)
        })
        .collect();
    if lakes.is_empty() {
        return Lakes::default();
    }
    for lake in &mut membership {
        *lake = lake.and_then(|id| accepted[id]);
    }
    Lakes {
        lakes,
        vertex_lake: membership,
    }
}

fn river_runs(
    mesh: &PlanetMesh,
    drainage: &Drainage,
    rivers: &[RiverSegment],
    membership: &[Option<usize>],
    candidates: &mut [Candidate],
) {
    let mut active = vec![false; membership.len()];
    for river in rivers {
        active[river.from] = true;
    }
    let mut runs = vec![0.0; membership.len()];
    for &from in &drainage.order {
        let (Some(lake), Some(to)) = (membership[from], drainage.receivers[from]) else {
            continue;
        };
        if active[from] && membership[to] == Some(lake) {
            runs[from] = runs[to] + arc(mesh.directions[from], mesh.directions[to]);
            candidates[lake].has_river |= runs[from] >= MINIMUM_RIVER_RUN;
        }
    }
}

fn basin_areas(
    mesh: &PlanetMesh,
    heights: &[f64],
    membership: &[Option<usize>],
    candidates: &mut [Candidate],
) {
    if !candidates.iter().any(|basin| basin.has_river) {
        return;
    }
    for face in &mesh.triangles {
        let ids = face.map(|vertex| vertex as usize);
        if let Some(lake) = ids.iter().find_map(|&vertex| membership[vertex]) {
            let basin = &mut candidates[lake];
            if basin.has_river && basin.area < MINIMUM_AREA {
                basin.area += clipped_area(
                    ids.map(|vertex| mesh.directions[vertex]),
                    ids.map(|vertex| heights[vertex]),
                    basin.level,
                );
            }
        }
    }
}

fn clipped_area(points: [DVec3; 3], heights: [f64; 3], level: f64) -> f64 {
    let mut polygon = [DVec3::ZERO; 4];
    let mut count = 0;
    for first in 0..3 {
        let next = (first + 1) % 3;
        let wet = heights[first] < level;
        if wet {
            polygon[count] = points[first];
            count += 1;
        }
        if wet != (heights[next] < level) {
            let t = (level - heights[first]) / (heights[next] - heights[first]);
            polygon[count] = points[first].lerp(points[next], t).normalize();
            count += 1;
        }
    }
    (1..count.saturating_sub(1))
        .map(|i| solid_angle(polygon[0], polygon[i], polygon[i + 1]))
        .sum()
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Spill {
    level: f64,
    vertex: usize,
}

impl Eq for Spill {}

impl Ord for Spill {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .level
            .total_cmp(&self.level)
            .then_with(|| other.vertex.cmp(&self.vertex))
    }
}

impl PartialOrd for Spill {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

struct EscapeRoutes {
    levels: Vec<f64>,
    receivers: Vec<Option<usize>>,
}

impl EscapeRoutes {
    fn new(graph: &SurfaceGraph, heights: &[f64], lakes: &Lakes) -> Self {
        let mut levels = vec![f64::INFINITY; heights.len()];
        let mut receivers = vec![None; heights.len()];
        let mut frontier = BinaryHeap::new();
        for (vertex, &height) in heights.iter().enumerate() {
            if height < 0.0 && lakes.level(vertex).is_none() {
                levels[vertex] = 0.0;
                if graph.neighbours[vertex]
                    .iter()
                    .any(|&next| heights[next] >= 0.0 || lakes.level(next).is_some())
                {
                    frontier.push(Spill { level: 0.0, vertex });
                }
            }
        }
        while let Some(Spill { level, vertex }) = frontier.pop() {
            // The lowest settled neighbour is the optimal route because all
            // incoming edges to this vertex share its height contribution.
            for &next in &graph.neighbours[vertex] {
                if !levels[next].is_finite() && lakes.permits_receiver(next, vertex) {
                    let level = level
                        .max(heights[next])
                        .max(lakes.level(next).unwrap_or(0.0));
                    levels[next] = level;
                    receivers[next] = Some(vertex);
                    frontier.push(Spill {
                        level,
                        vertex: next,
                    });
                }
            }
        }
        Self { levels, receivers }
    }

    fn tail(&self, lake: &Lake) -> Option<impl Iterator<Item = usize> + '_> {
        (self.levels[lake.outlet] <= lake.level)
            .then(|| successors(Some(lake.outlet), |&vertex| self.receivers[vertex]))
    }

    fn overflow(
        &self,
        anchor: usize,
        membership: &[Option<usize>],
        heights: &[f64],
        budget: &mut usize,
    ) -> Option<Vec<usize>> {
        let basin = membership[anchor];
        let mut route = Vec::new();
        let mut current = Some(anchor);
        while let Some(vertex) = current.filter(|_| *budget > 0) {
            *budget -= 1;
            if membership[vertex] == basin {
                // Equal-height sills can leave and re-enter a wet component.
                // Start at its last exit so the outlet is always dry.
                route.clear();
            } else {
                route.push(vertex);
            }
            current = self.receivers[vertex];
        }
        route.last().filter(|&&vertex| heights[vertex] < 0.0)?;
        Some(route)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terrain::TerrainOptions;

    fn fixture() -> (PlanetMesh, SurfaceGraph, Vec<f64>, Drainage, Lakes) {
        let points = [
            [-0.06, 0.0],
            [-0.04, 0.0],
            [-0.02, 0.0],
            [0.0, 0.0],
            [0.02, 0.0],
            [0.04, 0.0],
            [-0.03, 0.03],
            [-0.03, -0.03],
            [0.04, 0.03],
            [0.0, 0.05],
        ];
        let mesh = PlanetMesh {
            directions: points
                .map(|[x, y]| DVec3::new(x, y, 1.0).normalize())
                .to_vec(),
            triangles: [
                [0, 1],
                [1, 2],
                [2, 3],
                [3, 4],
                [4, 5],
                [2, 6],
                [6, 0],
                [2, 7],
                [7, 0],
                [5, 7],
                [4, 8],
            ]
            .map(|[a, b]| [a, b, 9])
            .to_vec(),
            radius: 2000.0,
        };
        let mut graph = SurfaceGraph::new(&mesh);
        graph.areas.fill(0.01);
        let heights = vec![-0.01, 0.02, 0.04, 0.01, 0.02, 0.06, 0.03, 0.05, 0.06, 0.1];
        let mut drainage = drainage::route(&mesh.directions, &graph, &heights);
        let receivers = vec![
            None,
            Some(0),
            Some(7),
            Some(4),
            Some(5),
            Some(7),
            Some(0),
            Some(0),
            Some(4),
            Some(8),
        ];
        let order = drainage::try_parent_order(&receivers).unwrap();
        drainage.replace_receivers(receivers, order, &graph, &heights);
        let rivers = drainage::select_rivers(
            &mesh.directions,
            &graph,
            &heights,
            &drainage,
            &settings(),
            &[],
        );
        let lakes = detect(&mesh, &graph, &heights, &drainage, &rivers);
        (mesh, graph, heights, drainage, lakes)
    }

    fn settings() -> TerrainOptions {
        TerrainOptions {
            river_catchment: 0.0001,
            river_depth: 0.0,
            ..TerrainOptions::default()
        }
    }

    #[test]
    fn detects_lowest_saddle_with_an_inland_river_run_and_preserves_actual_rainfall() {
        let (mesh, graph, heights, mut drainage, lakes) = fixture();
        assert_eq!(lakes.lakes.len(), 1);
        let lake = &lakes.lakes[0];
        assert_eq!(lake.outlet, 2);
        assert_eq!(lake.level.to_bits(), heights[2].to_bits());
        assert_eq!(lakes.basin(3), Some(0));
        assert_eq!(lakes.basin(4), Some(0));
        assert_eq!(lakes.basin(2), None);
        assert_eq!(lakes.basin(0), None);
        assert_eq!(lakes.level(10), None);

        assert!(lakes.connect(&graph, &heights, &mut drainage));
        assert_eq!(drainage.receivers[2], Some(1));
        assert_eq!(drainage.receivers[3], Some(2));
        assert_eq!(drainage.receivers[4], Some(3));
        assert!((drainage.catchment[2] - 0.05).abs() < 1.0e-12);
        assert!((drainage.catchment[0] - 0.09).abs() < 1.0e-12);

        let dry = RiverSegment {
            from: 5,
            to: 7,
            catchment: drainage.catchment[5],
        };
        assert!(
            detect(&mesh, &graph, &heights, &drainage, &[dry])
                .lakes
                .is_empty()
        );
    }

    #[test]
    fn rebinds_a_split_spill_route_and_keeps_a_valid_existing_dry_tail() {
        let (_, mut graph, mut heights, mut drainage, lakes) = fixture();
        drainage.receivers[2] = Some(6);
        assert!(lakes.connect(&graph, &heights, &mut drainage));
        assert_eq!(drainage.receivers[2], Some(6));

        graph.neighbours[2].retain(|&vertex| vertex != 1 && vertex != 6);
        graph.neighbours[1].retain(|&vertex| vertex != 2);
        graph.neighbours[6].retain(|&vertex| vertex != 2);
        graph.neighbours[2].push(10);
        graph.neighbours[1].push(10);
        graph.neighbours.push(vec![1, 2]);
        graph.areas.push(0.01);
        heights.push(0.03);
        drainage.receivers[2] = Some(7);
        drainage.receivers.push(Some(1));
        drainage.catchment.push(0.0);

        assert!(lakes.connect(&graph, &heights, &mut drainage));
        assert_eq!(drainage.receivers[2], Some(10));
        assert_eq!(drainage.receivers[10], Some(1));
        assert!((drainage.catchment[0] - 0.10).abs() < 1.0e-12);
    }

    #[test]
    fn a_split_spill_can_still_reach_the_sea_through_a_lower_lake() {
        let heights = [-0.01, 0.02, 0.01, 0.039, 0.03, 0.05, 0.033];
        let graph = SurfaceGraph {
            neighbours: vec![
                vec![1, 5],
                vec![0, 2],
                vec![1, 6],
                vec![4, 5, 6],
                vec![3],
                vec![0, 3],
                vec![2, 3],
            ],
            areas: vec![0.01; heights.len()],
        };
        let mut drainage = Drainage {
            receivers: vec![None, Some(0), Some(1), Some(5), Some(3), Some(0), Some(2)],
            catchment: vec![0.0; heights.len()],
            order: Vec::new(),
        };
        let lakes = Lakes {
            lakes: vec![
                Lake {
                    outlet: 3,
                    level: 0.04,
                    route: vec![3, 2, 1, 0],
                },
                Lake {
                    outlet: 1,
                    level: 0.02,
                    route: vec![1, 0],
                },
            ],
            vertex_lake: vec![None, None, Some(1), None, Some(0), None, None],
        };

        assert!(lakes.connect(&graph, &heights, &mut drainage));
        assert_eq!(drainage.receivers[3], Some(6));
        assert_eq!(drainage.receivers[6], Some(2));
        assert_eq!(drainage.receivers[2], Some(1));
        assert!((drainage.catchment[1] - 0.05).abs() < 1.0e-12);
    }

    #[test]
    fn shared_outlets_retry_when_a_retained_route_would_raise_the_lower_spill() {
        let heights = [-0.01, 0.05, 0.045, 0.04, 0.03, 0.045, 0.033];
        let graph = SurfaceGraph {
            neighbours: vec![
                vec![5, 6],
                vec![2, 3],
                vec![1],
                vec![1, 4, 5, 6],
                vec![3],
                vec![0, 3],
                vec![0, 3],
            ],
            areas: vec![0.01; heights.len()],
        };
        let mut drainage = Drainage {
            receivers: vec![None, Some(3), Some(1), Some(5), Some(3), Some(0), Some(0)],
            catchment: vec![0.0; heights.len()],
            order: Vec::new(),
        };
        let lakes = Lakes {
            lakes: vec![
                Lake {
                    outlet: 1,
                    level: 0.05,
                    route: vec![1, 3, 6, 0],
                },
                Lake {
                    outlet: 3,
                    level: 0.04,
                    route: vec![3, 6, 0],
                },
            ],
            vertex_lake: vec![None, None, Some(0), None, Some(1), None, None],
        };

        assert!(lakes.connect(&graph, &heights, &mut drainage));
        assert_eq!(drainage.receivers[1], Some(3));
        assert_eq!(drainage.receivers[3], Some(6));
        assert_eq!(drainage.receivers[5], Some(0));
        assert!((drainage.catchment[0] - 0.06).abs() < 1.0e-12);
    }

    #[test]
    fn fills_the_feeder_to_the_spill_grade_without_filling_the_lake_bed() {
        let (mesh, graph, mut heights, mut drainage, lakes) = fixture();
        heights[8] = 0.025;
        assert!(lakes.connect(&graph, &heights, &mut drainage));
        let before = heights.clone();
        let mut soil = vec![0.0; heights.len()];
        let (rivers, _) = drainage::repair_with_lakes(
            &mesh.directions,
            &graph,
            &mut heights,
            &mut soil,
            &settings(),
            &mut drainage,
            &[],
            &lakes,
        );
        assert!(rivers.iter().any(|river| (river.from, river.to) == (8, 4)));
        assert!(rivers.iter().all(|river| lakes.basin(river.from).is_none()));
        assert!(heights[8] > lakes.lakes[0].level);
        assert_eq!(heights[3..5], before[3..5]);
        assert_eq!(soil[3..5], [0.0, 0.0]);

        let high_threshold = TerrainOptions {
            river_catchment: 1.0,
            ..settings()
        };
        let (lifted, rivers) = drainage::lift_banks_with_lakes(
            &mesh.directions,
            &graph,
            &mut heights,
            &mut soil,
            &[],
            &high_threshold,
            &[],
            &lakes,
        )
        .unwrap();
        assert!(
            rivers
                .iter()
                .any(|river| river.from == lakes.lakes[0].outlet)
        );
        assert_eq!(lifted.receivers[3], Some(2));
        assert_eq!(heights[3..5], before[3..5]);
        assert_eq!(soil[3..5], [0.0, 0.0]);
    }
}
