use super::{Plan, RouteKind, StreetLayout, corridor, grade_options};
use crate::town::{ClearanceRect, TownError, TownInput, TownSettings, placement, roads};
use motu::{
    Vec2, Vec3,
    piers::PierLayout,
    roads::{MAX_ROAD_EDGES, grade_roads},
};

pub(in crate::town) struct PierRoad<'a> {
    pub start: Vec3,
    pub axis: Vec2,
    pub footprint: ClearanceRect,
    pub layout: Option<PierLayout>,
    pub reservations: &'a [ClearanceRect],
}

impl StreetLayout {
    /// Add a complete straight street to the selected town component.
    pub fn with_pier<'a, T>(
        &self,
        root: usize,
        candidates: impl Iterator<Item = PierRoad<'a>>,
        settings: &TownSettings,
        input: &TownInput,
        cancelled: &dyn Fn() -> bool,
        mut accept: impl FnMut(Self, &ClearanceRect) -> Option<T>,
    ) -> Result<Option<T>, TownError> {
        let mut candidates = candidates.peekable();
        if candidates.peek().is_none() {
            return Ok(None);
        }
        let config = settings
            .roads
            .expect("pier street requires configured roads");
        let options = grade_options(settings, input);
        let mut ring_nodes = vec![None; self.plan.nodes.len()];
        for strip in &self.roads.strips {
            let section = self.plan.sections[self.edge_to_section[strip.source]];
            if self.components[strip.start] == self.components[root]
                && let Some(ring) = section.ring
            {
                ring_nodes[strip.start] = Some(ring);
                ring_nodes[strip.end] = Some(ring);
            }
        }
        let mut targets = Vec::new();
        for pier in candidates {
            if pier.layout.is_none() {
                // The village can extend an existing outward street when it
                // already ends on the landward side of the installed ramp.
                for route in &self.plan.routes {
                    if let RouteKind::Exit(ring) = route.kind
                        && let Some(section) = self.plan.sections.get(route.sections.end - 1)
                        && self.components[section.edge.end] == self.components[root]
                    {
                        ring_nodes[section.edge.end] = Some(ring);
                    }
                }
            }
            let footprint = pier.footprint;
            let landing = pier.start.truncate();
            let mut grade = options;
            if pier.layout.is_none() {
                grade.min_height = grade
                    .min_height
                    .min(pier.start.z.max(input.sea_level + 0.25));
            }
            if !pier.start.is_finite()
                || pier.layout.is_some_and(|layout| !layout.shore.is_finite())
                || !pier.axis.is_normalized()
                || pier.start.z < grade.min_height
                || roads::obstructs(&self.roads, &footprint, true)
                || self.bridges.iter().any(|bridge| {
                    placement::overlaps(
                        &footprint,
                        &roads::bridge_clearance(&bridge.candidate, options.shoulder),
                        0.,
                    )
                })
            {
                continue;
            }
            targets.clear();
            targets.extend(ring_nodes.iter().enumerate().filter_map(|(node, &ring)| {
                let distance = self.plan.nodes[node].distance_squared(landing);
                ring.filter(|_| (4.0..=220_f32.powi(2)).contains(&distance))
                    .map(|ring| (distance, node, ring))
            }));
            targets.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            let mut graded = 0;
            for &(distance, node, ring) in &targets {
                if cancelled() {
                    return Err(TownError::Cancelled);
                }
                let target = self.plan.nodes[node];
                let forward = (landing - target) / distance.sqrt();
                if forward.dot(pier.axis) < 0.35 || !self.clear_turn(node, forward) {
                    continue;
                }
                let reach = config.access_road_half_width() + options.shoulder;
                let road = corridor(target, landing, reach, 0.);
                let past_junction =
                    target + forward * (2. * reach + 0.5).min(distance.sqrt() * 0.5);
                if placement::protected(&road, input)
                    || pier.reservations.iter().any(|reserve| {
                        (pier.layout.is_some() || *reserve != footprint)
                            && placement::overlaps(&road, reserve, 0.)
                    })
                    || placement::touches_river(&road, input, settings.river_margin)
                    || roads::obstructs(
                        &self.roads,
                        &corridor(past_junction, landing, reach, 0.),
                        false,
                    )
                    || ![0.25, 0.5, 0.75].into_iter().all(|t| {
                        let point = target.lerp(landing, t);
                        input
                            .terrain
                            .sample(point.x, point.y)
                            .is_some_and(|h| h >= grade.min_height)
                    })
                {
                    continue;
                }
                if let Some(layout) = self.grade_pier(
                    &pier,
                    node,
                    ring,
                    config.access_road_half_width(),
                    grade,
                    input,
                ) && let Some(accepted) = accept(layout, &footprint)
                {
                    return Ok(Some(accepted));
                }
                graded += 1;
                if graded >= 8 {
                    break;
                }
            }
        }
        Ok(None)
    }

    fn clear_turn(&self, node: usize, forward: Vec2) -> bool {
        let here = self.plan.nodes[node];
        self.roads.strips.iter().all(|strip| {
            let neighbour = match (strip.start, strip.end) {
                (start, end) if start == node => end,
                (start, end) if end == node => start,
                _ => return true,
            };
            forward.dot((self.plan.nodes[neighbour] - here).normalize()) < 0.75
        })
    }

    fn grade_pier(
        &self,
        pier: &PierRoad<'_>,
        target: usize,
        ring: usize,
        half_width: f32,
        grade: motu::roads::RoadGradeOptions,
        input: &TownInput,
    ) -> Option<Self> {
        // Own the trial topology so a rejected approach leaves the original network intact.
        let mut plan: Plan = self.plan.clone();
        let first = plan.sections.len();
        let landing = pier.start.truncate();
        plan.route(
            [plan.nodes[target], landing],
            half_width,
            RouteKind::Pier(ring),
        );
        let edge_to_section: Vec<_> = self
            .roads
            .strips
            .iter()
            .map(|strip| self.edge_to_section[strip.source])
            .chain(first..plan.sections.len())
            .collect();
        if edge_to_section.len() > MAX_ROAD_EDGES {
            return None;
        }
        let edges: Vec<_> = edge_to_section
            .iter()
            .map(|&index| plan.sections[index].edge)
            .collect();
        let roads = grade_roads(&plan.nodes, &edges, grade, |point| {
            if point == landing {
                Some(pier.start.z)
            } else {
                input.terrain.sample(point.x, point.y)
            }
        });
        if roads.strips.len() != edges.len() || roads.validate().is_err() {
            return None;
        }
        let height = roads.surface_height(landing)?;
        if (height - pier.start.z).abs() > 0.25 {
            return None;
        }
        let mut components = self.components.clone();
        components.resize(plan.nodes.len(), self.components[target]);
        Some(Self {
            roads,
            plan,
            components,
            edge_to_section,
            bridges: self.bridges.clone(),
            pier: pier.layout.map(|mut layout| {
                layout.start.z = height;
                layout
            }),
            pier_connected: true,
        })
    }
}
