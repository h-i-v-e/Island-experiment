//! Natural catchments connected by sea-seeded minimax spills and downhill incision.
//! Unlike a planar DEM, this graph has no outside border: every submerged site is a root.
//! See [Barnes et al.](https://arxiv.org/abs/1511.04463) (adapted, not copied).
use super::{
    RiverSegment, TerrainOptions,
    graph::{SurfaceGraph, arc},
    lakes::Lakes,
};
use crate::{DVec3, PlanetError};
use std::{
    cmp::Ordering,
    collections::{BinaryHeap, HashMap},
};

#[path = "river_contacts.rs"]
mod river_contacts;

#[path = "river_sources.rs"]
mod river_sources;
pub(super) use river_sources::retain_sources;

#[derive(Debug, PartialEq)]
pub struct Drainage {
    /// A land site's next adjacent site on its sea-connected spill path.
    /// Unselected depressions may cross rising raw terrain; accepted channels
    /// fill upstream dips to their spill grade. Ocean roots have no receiver.
    pub receivers: Vec<Option<usize>>,
    /// Accumulated rainfall catchment, in unit-sphere steradians.
    pub catchment: Vec<f64>,
    /// Parent-before-child order used for linear-time accumulation/validation.
    pub(super) order: Vec<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct State {
    spill: f64,
    distance: f64,
    vertex: usize,
}
impl Eq for State {}
impl Ord for State {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .spill
            .total_cmp(&self.spill)
            .then_with(|| other.distance.total_cmp(&self.distance))
            .then_with(|| other.vertex.cmp(&self.vertex))
    }
}
impl PartialOrd for State {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[path = "drainage_routing.rs"]
mod routing;
pub(super) use river_sources::select as select_rivers;
pub(super) use routing::route;
pub(super) use routing::try_parent_order;

fn prefer_downhill(
    directions: &[DVec3],
    graph: &SurfaceGraph,
    heights: &[f64],
    ranks: &[usize],
    order: &[usize],
    receivers: &mut [Option<usize>],
    lakes: &Lakes,
) {
    // Prefer the steepest already-connected downhill neighbour where there is
    // one. The flood parent supplies a deterministic route out of a dry pit.
    for &i in order {
        if heights[i] < 0.0 || lakes.basin(i).is_some() {
            continue;
        }
        let natural = graph.neighbours[i]
            .iter()
            .copied()
            .filter(|&j| {
                ranks[j] < ranks[i] && lakes.lake_level(j).unwrap_or(heights[j]) < heights[i]
            })
            .max_by(|&a, &b| {
                let slope = |j| {
                    (heights[i] - lakes.lake_level(j).unwrap_or(heights[j]))
                        / arc(directions[i], directions[j])
                };
                slope(a).total_cmp(&slope(b)).then_with(|| b.cmp(&a))
            });
        if natural.is_some() {
            receivers[i] = natural;
        }
    }
}

impl Drainage {
    pub(super) fn replace_receivers(
        &mut self,
        receivers: Vec<Option<usize>>,
        order: Vec<usize>,
        graph: &SurfaceGraph,
        heights: &[f64],
    ) {
        self.receivers = receivers;
        self.order = order;
        self.accumulate(graph, heights);
    }

    fn accumulate(&mut self, graph: &SurfaceGraph, heights: &[f64]) {
        for (i, catchment) in self.catchment.iter_mut().enumerate() {
            *catchment = if self.receivers[i].is_some() || heights[i] >= 0.0 {
                graph.areas[i]
            } else {
                0.0
            };
        }
        for &i in self.order.iter().rev() {
            if let Some(target) = self.receivers[i] {
                self.catchment[target] += self.catchment[i];
            }
        }
    }
}

/// Finish banks by lifting, never incising. A bank can be finalized only after
/// all its downstream bank neighbours, so an upstream dip is raised to their
/// maximum height. The same sea-seeded flood raises any newly trapped feeding
/// terrain and builds valid downhill receivers on the finished surface.
#[cfg(test)]
pub(super) fn lift_banks(
    directions: &[DVec3],
    graph: &SurfaceGraph,
    heights: &mut [f64],
    soil: &mut [f64],
    upstream_banks: &[(usize, usize)],
    options: &TerrainOptions,
) -> Result<(Drainage, Vec<RiverSegment>), PlanetError> {
    lift_banks_with_sources(
        directions,
        graph,
        heights,
        soil,
        upstream_banks,
        options,
        &[],
    )
}

#[cfg(test)]
pub(super) fn lift_banks_with_sources(
    directions: &[DVec3],
    graph: &SurfaceGraph,
    heights: &mut [f64],
    soil: &mut [f64],
    upstream_banks: &[(usize, usize)],
    options: &TerrainOptions,
    inherited_sources: &[DVec3],
) -> Result<(Drainage, Vec<RiverSegment>), PlanetError> {
    lift_banks_with_lakes(
        directions,
        graph,
        heights,
        soil,
        upstream_banks,
        options,
        inherited_sources,
        &Lakes::default(),
    )
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub(super) fn lift_banks_with_lakes(
    directions: &[DVec3],
    graph: &SurfaceGraph,
    heights: &mut [f64],
    soil: &mut [f64],
    upstream_banks: &[(usize, usize)],
    options: &TerrainOptions,
    inherited_sources: &[DVec3],
    lakes: &Lakes,
) -> Result<(Drainage, Vec<RiverSegment>), PlanetError> {
    let count = heights.len();
    let mut upstream = HashMap::<usize, Vec<usize>>::new();
    let mut pending = vec![0_usize; count];
    for &(down, up) in upstream_banks {
        if lakes.lake_level(down).is_some() || lakes.level(up).is_some() {
            continue;
        }
        upstream.entry(down).or_default().push(up);
        pending[up] += 1;
    }
    let mut floors = vec![f64::NEG_INFINITY; count];
    let mut candidates = vec![f64::INFINITY; count];
    let mut distances = vec![f64::INFINITY; count];
    let mut receivers = vec![None; count];
    let mut ranks = vec![usize::MAX; count];
    let mut order = Vec::with_capacity(count);
    let mut queue = BinaryHeap::new();
    for (vertex, &height) in heights.iter().enumerate() {
        if height < 0.0 && lakes.level(vertex).is_none() {
            queue.push(State {
                spill: height,
                distance: 0.0,
                vertex,
            });
        }
    }
    while let Some(state) = queue.pop() {
        let i = state.vertex;
        if ranks[i] != usize::MAX {
            continue;
        }
        ranks[i] = order.len();
        order.push(i);
        let fixed = lakes.level(i);
        let height = fixed.unwrap_or(state.spill);
        if height < state.spill {
            return Err(PlanetError::InvalidTopology(
                "river bank grading raised a lake spill",
            ));
        }
        if fixed.is_none() {
            soil[i] += height - heights[i];
            heights[i] = height;
        }
        for &j in &graph.neighbours[i] {
            let target_fixed = lakes.level(j);
            if ranks[j] != usize::MAX
                || (heights[j] < 0.0 && target_fixed.is_none())
                || !lakes.permits_receiver(j, i)
            {
                continue;
            }
            let floor = if target_fixed.is_some() {
                height
            } else {
                height.next_up()
            };
            let distance = state.distance + arc(directions[i], directions[j]);
            if floor < candidates[j]
                || (floor.total_cmp(&candidates[j]).is_eq() && distance < distances[j])
            {
                candidates[j] = floor;
                distances[j] = distance;
                receivers[j] = Some(i);
                if pending[j] == 0 {
                    queue.push(State {
                        spill: target_fixed.unwrap_or(heights[j]).max(floors[j]).max(floor),
                        distance,
                        vertex: j,
                    });
                }
            }
        }
        for &j in upstream.get(&i).into_iter().flatten() {
            floors[j] = floors[j].max(height);
            pending[j] -= 1;
            if pending[j] == 0 && candidates[j].is_finite() {
                queue.push(State {
                    spill: heights[j].max(floors[j]).max(candidates[j]),
                    distance: distances[j],
                    vertex: j,
                });
            }
        }
    }
    if order.len() != count {
        return Err(PlanetError::InvalidTopology(
            "river bank order cannot reach sea",
        ));
    }
    prefer_downhill(
        directions,
        graph,
        heights,
        &ranks,
        &order,
        &mut receivers,
        lakes,
    );
    let mut drainage = Drainage {
        receivers,
        catchment: vec![0.0; count],
        order,
    };
    if !lakes.connect(graph, heights, &mut drainage) {
        return Err(PlanetError::InvalidTopology(
            "finished lake spill cannot reach the sea",
        ));
    }
    drainage.accumulate(graph, heights);
    let rivers = river_sources::select_with_lakes(
        directions,
        graph,
        heights,
        &drainage,
        options,
        inherited_sources,
        lakes,
    );
    Ok((drainage, rivers))
}

#[cfg(test)]
pub(super) fn carve(
    directions: &[DVec3],
    graph: &SurfaceGraph,
    heights: &mut [f64],
    soil: &mut [f64],
    options: &TerrainOptions,
) -> (Drainage, Vec<RiverSegment>, f64) {
    carve_with_sources(directions, graph, heights, soil, options, &[])
}

#[cfg(test)]
pub(super) fn carve_with_sources(
    directions: &[DVec3],
    graph: &SurfaceGraph,
    heights: &mut [f64],
    soil: &mut [f64],
    options: &TerrainOptions,
    inherited_sources: &[DVec3],
) -> (Drainage, Vec<RiverSegment>, f64) {
    let mut drainage = route(directions, graph, heights);
    let threshold = options.river_catchment * 4.0 * std::f64::consts::PI;
    let selected = river_sources::select(
        directions,
        graph,
        heights,
        &drainage,
        options,
        inherited_sources,
    );
    let mut removed = 0.0;
    for river in selected {
        let i = river.from;
        let depth = options.river_depth * (river.catchment / threshold).sqrt().min(4.0);
        heights[i] -= depth;
        soil[i] = (soil[i] - depth).max(0.0);
        removed += depth * graph.areas[i];
    }
    let (rivers, _) = repair_with_sources(
        directions,
        graph,
        heights,
        soil,
        options,
        &mut drainage,
        inherited_sources,
    );
    (drainage, rivers, removed)
}

#[cfg(test)]
pub(super) fn repair(
    directions: &[DVec3],
    graph: &SurfaceGraph,
    heights: &mut [f64],
    soil: &mut [f64],
    options: &TerrainOptions,
    drainage: &mut Drainage,
) -> (Vec<RiverSegment>, f64) {
    repair_with_sources(directions, graph, heights, soil, options, drainage, &[])
}

/// Attach physical width contacts before freezing profiles. Each round rebuilds
/// real catchments and tapered widths; it never adds painted branch rainfall.
/// An established donor must improve its immutable downstream spill head, or
/// shorten a route at equal head. Incidental connector runoff is recomputed.
#[cfg(test)]
pub(super) fn connect_contacts(
    directions: &[DVec3],
    graph: &SurfaceGraph,
    heights: &[f64],
    options: &TerrainOptions,
    drainage: &mut Drainage,
    rivers: &[RiverSegment],
) -> bool {
    connect_contacts_with_lakes(
        directions,
        graph,
        heights,
        options,
        drainage,
        rivers,
        &Lakes::default(),
    )
}

pub(super) fn connect_contacts_with_lakes(
    directions: &[DVec3],
    graph: &SurfaceGraph,
    heights: &[f64],
    options: &TerrainOptions,
    drainage: &mut Drainage,
    rivers: &[RiverSegment],
    lakes: &Lakes,
) -> bool {
    if lakes.lakes.is_empty() {
        return resolve_contacts(directions, graph, heights, options, drainage, rivers, lakes);
    }
    // A dry capture can reroute the tail after a spill. Stage all contacts
    // until the complete lake receiver forest has been recertified.
    let mut staged = Drainage {
        receivers: drainage.receivers.clone(),
        catchment: drainage.catchment.clone(),
        order: drainage.order.clone(),
    };
    if !resolve_contacts(
        directions,
        graph,
        heights,
        options,
        &mut staged,
        rivers,
        lakes,
    ) || !lakes.connect(graph, heights, &mut staged)
        || staged.receivers == drainage.receivers
    {
        return false;
    }
    *drainage = staged;
    true
}

fn resolve_contacts(
    directions: &[DVec3],
    graph: &SurfaceGraph,
    heights: &[f64],
    options: &TerrainOptions,
    drainage: &mut Drainage,
    rivers: &[RiverSegment],
    lakes: &Lakes,
) -> bool {
    let mut plan = river_contacts::ContactPlan::new(heights.len());
    let mut selected = rivers.to_vec();
    let mut changed = false;
    while river_contacts::join_with_lakes(
        directions, graph, heights, options, drainage, &selected, &mut plan, lakes,
    ) > 0
    {
        changed = true;
        drainage.order = routing::parent_order(&drainage.receivers);
        drainage.accumulate(graph, heights);
        selected = river_sources::select_with_lakes(
            directions,
            graph,
            heights,
            drainage,
            options,
            &[],
            lakes,
        );
    }
    changed
}

/// Fill only accepted channel dips up to their downstream spill grade. The
/// returned material is imported hydrological fill, like final bank support;
/// it is accounted separately from sediment excavated and exported downstream.
#[cfg(test)]
pub(super) fn repair_with_sources(
    directions: &[DVec3],
    graph: &SurfaceGraph,
    heights: &mut [f64],
    soil: &mut [f64],
    options: &TerrainOptions,
    drainage: &mut Drainage,
    inherited_sources: &[DVec3],
) -> (Vec<RiverSegment>, f64) {
    repair_with_lakes(
        directions,
        graph,
        heights,
        soil,
        options,
        drainage,
        inherited_sources,
        &Lakes::default(),
    )
}

/// Repair dry reaches on drainage already routed through the accepted lakes.
#[allow(clippy::too_many_arguments)]
pub(super) fn repair_with_lakes(
    directions: &[DVec3],
    graph: &SurfaceGraph,
    heights: &mut [f64],
    soil: &mut [f64],
    options: &TerrainOptions,
    drainage: &mut Drainage,
    inherited_sources: &[DVec3],
    lakes: &Lakes,
) -> (Vec<RiverSegment>, f64) {
    // Receiver roots belong to the ocean captured when routing began. A bed
    // cut below zero is still a channel, and must not erase its downstream path.
    drainage.accumulate(graph, heights);
    let mut rivers = river_sources::select_with_lakes(
        directions,
        graph,
        heights,
        drainage,
        options,
        inherited_sources,
        lakes,
    );
    // Zero-depth callers are finishing a frozen profile. Physical joins belong
    // to the explicit pre-profile pass with its actual channel settings.
    if options.river_depth > 0.0
        && connect_contacts_with_lakes(
            directions, graph, heights, options, drainage, &rivers, lakes,
        )
    {
        rivers = river_sources::select_with_lakes(
            directions,
            graph,
            heights,
            drainage,
            options,
            inherited_sources,
            lakes,
        );
    }
    let mut active = vec![false; heights.len()];
    for river in &rivers {
        active[river.from] = true;
    }
    let mut added = 0.0;
    for &i in &drainage.order {
        if !active[i] || lakes.level(i).is_some() {
            continue;
        }
        let Some(target) = drainage.receivers[i] else {
            continue;
        };
        let downstream = lakes.level(target).unwrap_or(heights[target]);
        let floor =
            (downstream + 1.0e-6 * arc(directions[i], directions[target])).max(0.0_f64.next_up());
        let fill = (floor - heights[i]).max(0.0);
        heights[i] += fill;
        soil[i] += fill;
        added += fill * graph.areas[i];
    }
    (rivers, added)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PlanetOptions, generate};

    #[test]
    fn bank_dips_lift_upstream_independently_and_feeding_pits_lift_without_new_incision() {
        let directions: Vec<_> = (0..10)
            .map(|i| DVec3::new(f64::from(i) * 0.001, 0.0, 1.0).normalize())
            .collect();
        let graph = SurfaceGraph {
            neighbours: vec![
                vec![1, 3, 6],
                vec![0, 2, 3, 4, 6, 7],
                vec![1, 4, 5, 7, 8],
                vec![0, 1, 4],
                vec![1, 2, 3, 5, 9],
                vec![2, 4],
                vec![0, 1, 7],
                vec![1, 2, 6, 8],
                vec![2, 7],
                vec![4],
            ],
            areas: vec![1.0; 10],
        };
        let before = [
            -0.01, 0.01, 0.02, 0.04, 0.01, 0.03, 0.02, 0.005, 0.015, 0.001,
        ];
        let mut heights = before;
        let mut soil = [0.0; 10];
        let edges = [(3, 4), (4, 5), (6, 7), (7, 8)];
        let (drains, _) = lift_banks(
            &directions,
            &graph,
            &mut heights,
            &mut soil,
            &edges,
            &TerrainOptions::default(),
        )
        .unwrap();
        for (down, up) in edges {
            assert!(heights[up] >= heights[down]);
        }
        assert!((heights[5] - 0.04).abs() < 1.0e-12);
        assert!(
            (heights[8] - 0.02).abs() < 1.0e-12,
            "the opposite bank has its own floor"
        );
        assert!(
            heights[9] > heights[4],
            "lift the trapped feeder instead of cutting the bank"
        );
        assert_eq!(
            &heights[..3],
            &before[..3],
            "sea and channel bed stay unchanged"
        );
        for i in 0..heights.len() {
            assert!(heights[i] >= before[i]);
            assert!((soil[i] - (heights[i] - before[i])).abs() < 1.0e-12);
            let mut current = i;
            for _ in 0..heights.len() {
                let Some(next) = drains.receivers[current] else {
                    break;
                };
                assert!(graph.neighbours[current].contains(&next));
                assert!(heights[current] > heights[next]);
                current = next;
            }
            assert!(heights[current] < 0.0);
        }
    }

    #[test]
    fn closed_land_pits_breach_to_any_submerged_site() {
        let mesh = generate(PlanetOptions {
            vertex_count: 64,
            ..PlanetOptions::default()
        })
        .unwrap();
        let graph = SurfaceGraph::new(&mesh);
        let mut heights = vec![0.08; 64];
        let separate_basin = (1..64).find(|i| !graph.neighbours[0].contains(i)).unwrap();
        let dry_pit = (1..64).find(|&i| i != separate_basin).unwrap();
        heights[0] = -0.03;
        heights[separate_basin] = -0.01;
        heights[dry_pit] = 0.001; // Dry local depression behind the high rim.
        let (drains, _, _) = carve(
            &mesh.directions,
            &graph,
            &mut heights,
            &mut vec![0.002; 64],
            &TerrainOptions {
                river_catchment: 1.0e-8,
                ..TerrainOptions::default()
            },
        );
        for start in 0..64 {
            let mut current = start;
            for _ in 0..64 {
                let Some(next) = drains.receivers[current] else {
                    break;
                };
                assert!(graph.neighbours[current].contains(&next));
                assert!(heights[next] < heights[current]);
                current = next;
            }
            assert!(heights[current] < 0.0, "site {start} must reach water");
        }
        assert!(drains.receivers[0].is_none() && drains.receivers[separate_basin].is_none());
    }

    #[test]
    fn dry_and_fully_submerged_worlds_are_valid_without_forced_outlets() {
        let mesh = generate(PlanetOptions {
            vertex_count: 32,
            ..PlanetOptions::default()
        })
        .unwrap();
        let graph = SurfaceGraph::new(&mesh);
        for height in [0.1, -0.1, 0.0] {
            let mut heights = vec![height; 32];
            let (drains, rivers, removed) = carve(
                &mesh.directions,
                &graph,
                &mut heights,
                &mut vec![0.002; 32],
                &TerrainOptions::default(),
            );
            assert!(drains.receivers.iter().all(Option::is_none));
            assert!(rivers.is_empty());
            assert!(removed.abs() < f64::EPSILON);
            assert!(heights.iter().all(|&h| (h - height).abs() < f64::EPSILON));
        }
    }
}
