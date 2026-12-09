mod pier;
pub(in crate::town) use pier::PierRoad;

use super::{CurbExits, corridor, strip_ends};
use crate::{
    collision::BoxCollider,
    terrain_support::PlacementPose,
    town::{
        BridgeCandidate, TownError, TownInput, TownRoadExit, TownRoadSettings, TownSettings,
        placement,
    },
};
use motu::{
    Vec2,
    bridges::{BridgeChannel, BridgeKind, BridgeRequest, BridgeSurface, fit_bridge},
    roads::{MAX_ROAD_EDGES, RoadEdge, RoadGradeOptions, RoadNetwork, RoadStrip, grade_roads},
};
use std::{collections::HashMap, ops::Range};

const DIRECTIONS: [Vec2; 4] = [Vec2::X, Vec2::Y, Vec2::NEG_X, Vec2::NEG_Y];
const EDGE_LENGTH: f32 = 8.;

pub(in crate::town) struct StreetLayout {
    pub roads: RoadNetwork,
    plan: Plan,
    components: Vec<Option<usize>>,
    edge_to_section: Vec<usize>,
    bridges: Vec<StreetBridge>,
    pier: Option<motu::piers::PierLayout>,
    pier_connected: bool,
}

#[derive(Clone)]
struct StreetBridge {
    nodes: [usize; 2],
    candidate: BridgeCandidate,
}

pub(in crate::town) struct Streets {
    pub network: RoadNetwork,
    pub exits: Vec<TownRoadExit>,
    pub curb_exits: CurbExits,
    pub bridges: Vec<BridgeCandidate>,
    pub ring_length: f32,
    pub ring_count: usize,
    pub rows: Vec<Vec<super::frontage::Row>>,
    pub pier: Option<motu::piers::PierLayout>,
    pub pier_connected: bool,
}

impl StreetLayout {
    pub fn same_component(&self, first: usize, second: usize) -> bool {
        self.components[first] == self.components[second]
    }

    pub fn inner_strips(&self) -> impl Iterator<Item = &RoadStrip> {
        self.roads.strips.iter().filter(|strip| {
            self.edge_to_section[strip.source] < self.plan.inner_section_count
                && self.components[strip.start].is_some()
        })
    }

    pub fn finish(mut self, root: usize) -> Streets {
        let selected = self.components[root];
        let on_street = |node| self.components[node] == selected;
        self.roads.retain_strips(|strip| on_street(strip.start));
        let exits = self.road_exits();
        let ring_strips = self.roads.strips.iter().filter_map(|strip| {
            self.plan.sections[self.edge_to_section[strip.source]]
                .ring
                .map(|ring| (strip, ring))
        });
        let (ring_count, ring_length) =
            ring_strips.fold((0, 0.), |(count, length), (strip, ring)| {
                (
                    count.max(ring + 1),
                    length + self.plan.nodes[strip.start].distance(self.plan.nodes[strip.end]),
                )
            });
        let rows = super::frontage::rows(&self.roads, ring_count, &|strip| {
            self.plan.sections[self.edge_to_section[strip.source]].frontage_ring
        });
        let curb_exits = CurbExits {
            ring: self.outer_ring_exits(ring_count),
            fallback: if exits.is_empty() {
                self.outer_curb_exits(ring_count)
            } else {
                Vec::new()
            },
        };
        Streets {
            network: self.roads,
            exits,
            curb_exits,
            bridges: self
                .bridges
                .into_iter()
                .filter(|bridge| on_street(bridge.nodes[0]))
                .map(|bridge| bridge.candidate)
                .collect(),
            ring_length,
            ring_count,
            rows,
            pier: self.pier,
            pier_connected: self.pier_connected,
        }
    }

    fn outer_ring_exits(&self, ring_count: usize) -> Vec<TownRoadExit> {
        let Some(outer) = ring_count.checked_sub(1) else {
            return Vec::new();
        };
        let mut degree = vec![0; self.plan.nodes.len()];
        let mut ring = vec![[None; 2]; self.plan.nodes.len()];
        for strip in &self.roads.strips {
            let section = &self.plan.sections[self.edge_to_section[strip.source]];
            for node in [strip.start, strip.end] {
                degree[node] += 1;
                if section.ring == Some(outer) {
                    let ends = &mut ring[node];
                    ends[usize::from(ends[0].is_some())] = Some(strip);
                }
            }
        }
        for bridge in &self.bridges {
            for node in bridge.nodes {
                degree[node] += 1;
            }
        }

        let mut exits = Vec::new();
        for (node, [first, second]) in ring.into_iter().enumerate() {
            if let [Some(a), Some(b)] = [first, second] {
                let ray = |strip: &RoadStrip| {
                    let other = if strip.start == node {
                        strip.end
                    } else {
                        strip.start
                    };
                    (self.plan.nodes[other] - self.plan.nodes[node]).normalize()
                };
                let (a_ray, b_ray) = (ray(a), ray(b));
                // Collinear strips only meet at a grading seam.
                if a_ray.perp_dot(b_ray).abs() > 0.5 {
                    let outward = -(a_ray + b_ray).normalize();
                    if let Some(junction) = self.roads.junctions.iter().find(|j| j.node == node) {
                        let outside = junction.point + outward * (2. * junction.radius);
                        if let Some(edge) = junction.ray_entry(outside, -outward, 0.) {
                            exits.push(ring_exit(edge, junction.height, outward, a.half_width));
                        }
                    }
                }
            } else if let (Some(strip), 1) = (first, degree[node]) {
                append_dead_end_exits(&mut exits, strip, node);
            }
        }
        exits
    }

    fn outer_curb_exits(&self, ring_count: usize) -> Vec<TownRoadExit> {
        let outer = ring_count.checked_sub(1);
        self.roads
            .strips
            .iter()
            .filter_map(|strip| {
                let section = &self.plan.sections[self.edge_to_section[strip.source]];
                if section.ring.is_none() || section.ring != outer {
                    return None;
                }
                let (from, to) = strip_ends(strip);
                // Rings are authored anticlockwise. The right curb always faces away from town.
                let outward = -(to - from).try_normalize()?.perp();
                let middle = (from + to) * 0.5;
                let curb = middle + outward * strip.half_width;
                let height = strip.surface_height(middle)?;
                Some(TownRoadExit {
                    settlement_index: 0,
                    position: [curb.x, curb.y, height],
                    direction: outward.to_array(),
                    half_width: strip.half_width,
                    curb: true,
                })
            })
            .collect()
    }

    fn road_exits(&self) -> Vec<TownRoadExit> {
        self.plan
            .routes
            .iter()
            .filter_map(|route| {
                if !matches!(route.kind, RouteKind::Exit(_)) {
                    return None;
                }
                // Grading removes incomplete exits as a whole. Their terminal
                // section survives only on a connected, fully graded outward route.
                let terminal = route.sections.end - 1;
                let strip = self
                    .roads
                    .strips
                    .iter()
                    .find(|strip| self.edge_to_section[strip.source] == terminal)?;
                let end = strip.stations.last()?;
                let direction = (end.point - strip.stations.first()?.point).try_normalize()?;
                Some(TownRoadExit {
                    settlement_index: 0,
                    position: [end.point.x, end.point.y, end.height],
                    direction: direction.to_array(),
                    half_width: strip.half_width,
                    curb: false,
                })
            })
            .collect()
    }
}

fn ring_exit(point: Vec2, height: f32, outward: Vec2, half_width: f32) -> TownRoadExit {
    TownRoadExit {
        settlement_index: 0,
        position: [point.x, point.y, height],
        direction: outward.to_array(),
        half_width,
        curb: true,
    }
}

fn append_dead_end_exits(exits: &mut Vec<TownRoadExit>, strip: &RoadStrip, node: usize) {
    let (from, to) = strip_ends(strip);
    let Some(forward) = (to - from).try_normalize() else {
        return;
    };
    let (end, heading) = if strip.end == node {
        (strip.stations.last().unwrap(), forward)
    } else {
        (strip.stations.first().unwrap(), -forward)
    };
    exits.push(ring_exit(end.point, end.height, heading, strip.half_width));

    // The obstruction that cut off the ring can block the straight departure.
    // Offer the outside curb just inside the cap to leave room for both wheels.
    let middle = end.point - heading * (1.0_f32.min(from.distance(to) * 0.5));
    let outward = -forward.perp();
    if let Some(height) = strip.surface_height(middle) {
        exits.push(ring_exit(
            middle + outward * strip.half_width,
            height,
            outward,
            strip.half_width,
        ));
    }
}

#[derive(Clone, Copy)]
struct Section {
    edge: RoadEdge,
    ring: Option<usize>,
    frontage_ring: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RouteKind {
    Ring(usize),
    Cross(usize),
    Exit(usize),
    Pier(usize),
}

#[derive(Clone)]
struct Route {
    sections: Range<usize>,
    kind: RouteKind,
}

#[derive(Clone, Default)]
struct Plan {
    nodes: Vec<Vec2>,
    lookup: HashMap<[u32; 2], usize>,
    sections: Vec<Section>,
    routes: Vec<Route>,
    min_span: f32,
    inner_section_count: usize,
}

impl Plan {
    fn key(point: Vec2) -> [u32; 2] {
        point
            .to_array()
            .map(|v| if v == 0. { 0 } else { v.to_bits() })
    }

    fn node(&mut self, point: Vec2) -> usize {
        *self.lookup.entry(Self::key(point)).or_insert_with(|| {
            self.nodes.push(point);
            self.nodes.len() - 1
        })
    }

    fn route<const N: usize>(&mut self, points: [Vec2; N], half_width: f32, kind: RouteKind) {
        let start = self.sections.len();
        for pair in points.windows(2) {
            self.sections(pair[0], pair[1], half_width, kind);
        }
        self.routes.push(Route {
            sections: start..self.sections.len(),
            kind,
        });
    }

    // Each ring is added in order and the plan is limited by the shared road edge budget.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn sections(&mut self, from: Vec2, to: Vec2, half_width: f32, kind: RouteKind) {
        let length = (to - from).length();
        // A short strip between two junctions must reserve both seam offsets.
        let count = (length / EDGE_LENGTH)
            .ceil()
            .min((length / self.min_span).floor().max(1.)) as u16;
        let mut start = self.node(from);
        for step in 1..=count {
            let point = if step == count {
                to
            } else {
                from.lerp(to, f32::from(step) / f32::from(count))
            };
            let end = self.node(point);
            self.sections.push(Section {
                edge: RoadEdge {
                    start,
                    end,
                    half_width,
                },
                ring: match kind {
                    RouteKind::Ring(index) => Some(index),
                    _ => None,
                },
                frontage_ring: match kind {
                    RouteKind::Ring(index)
                    | RouteKind::Cross(index)
                    | RouteKind::Exit(index)
                    | RouteKind::Pier(index) => index,
                },
            });
            start = end;
        }
    }
}

fn plan(bounds: BoxCollider, roads: TownRoadSettings, ring_count: usize) -> Option<(Plan, f32)> {
    let width = roads
        .street_half_width()
        .max(roads.access_road_half_width());
    let extent = [bounds.max[0], bounds.max[1], -bounds.min[0], -bounds.min[1]]
        .into_iter()
        .fold(0., f32::max);
    let corner = roads
        .street_half_width()
        .hypot(roads.access_road_half_width());
    let inner = extent + roads.shoulder_width() + corner + 2.;
    let mut plan = Plan {
        min_span: width * 2. + 0.5,
        ..Plan::default()
    };
    let mut radius = inner;
    let mut previous = None;
    for index in 0..ring_count {
        for direction in DIRECTIONS {
            let tangent = direction.perp();
            plan.route(
                [
                    (direction - tangent) * radius,
                    direction * radius,
                    (direction + tangent) * radius,
                ],
                roads.street_half_width(),
                RouteKind::Ring(index),
            );
        }
        if let Some(prior) = previous {
            for direction in DIRECTIONS {
                plan.route(
                    [direction * prior, direction * radius],
                    roads.access_road_half_width(),
                    RouteKind::Cross(index),
                );
            }
        } else {
            plan.inner_section_count = plan.sections.len();
        }
        if plan.sections.len() > MAX_ROAD_EDGES {
            return None;
        }
        previous = Some(radius);
        radius += roads.ring_spacing;
    }
    let last = previous?;
    let exit = last + roads.ring_spacing * 0.60;
    for direction in DIRECTIONS {
        plan.route(
            [direction * last, direction * exit],
            roads.access_road_half_width(),
            RouteKind::Exit(ring_count - 1),
        );
    }
    (plan.sections.len() <= MAX_ROAD_EDGES).then_some((plan, inner))
}

pub(in crate::town) fn layout(
    bounds: BoxCollider,
    pose: PlacementPose,
    settings: &TownSettings,
    input: &TownInput,
    reservations: &[super::ClearanceRect],
    ring_count: usize,
    cancelled: &dyn Fn() -> bool,
) -> Result<Option<StreetLayout>, TownError> {
    let Some(config) = settings.roads else {
        return Ok(None);
    };
    let Some((mut plan, _)) = plan(bounds, config, ring_count) else {
        return Ok(None);
    };
    for point in &mut plan.nodes {
        let world = pose.world_point([point.x, point.y, 0.]);
        *point = Vec2::new(world[0], world[1]);
    }
    plan.lookup = plan
        .nodes
        .iter()
        .enumerate()
        .map(|(node, &point)| (Plan::key(point), node))
        .collect();
    let mut eligible = vec![false; plan.sections.len()];
    let mut river_sections = vec![false; plan.sections.len()];
    for (index, section) in plan.sections.iter().enumerate() {
        if cancelled() {
            return Err(TownError::Cancelled);
        }
        let edge = section.edge;
        let (from, to) = (plan.nodes[edge.start], plan.nodes[edge.end]);
        let radius = config
            .street_half_width()
            .max(config.access_road_half_width())
            * std::f32::consts::SQRT_2;
        let reach = radius + config.shoulder_width();
        let corridor = corridor(from, to, reach, reach);
        if placement::protected(&corridor, input)
            || placement::overlaps_any(&corridor, reservations)
        {
            continue;
        }
        if placement::touches_river(&corridor, input, settings.river_margin) {
            river_sections[index] = true;
        } else {
            eligible[index] = true;
        }
    }
    let (roads, edge_to_section) = grade_complete_access(
        &plan,
        eligible,
        grade_options(settings, input),
        &|point: Vec2| {
            (!cancelled())
                .then(|| input.terrain.sample(point.x, point.y))
                .flatten()
        },
        cancelled,
    )?;
    let bridges = bridge_candidates(
        &plan,
        &roads,
        &edge_to_section,
        &river_sections,
        input,
        settings,
    );
    let roots = roads
        .strips
        .iter()
        .filter(|strip| edge_to_section[strip.source] < plan.inner_section_count)
        .map(|strip| strip.start);
    let components = connected_to_centre(&roads, &bridges, &plan, roots);
    Ok(components
        .iter()
        .any(Option::is_some)
        .then_some(StreetLayout {
            roads,
            plan,
            components,
            edge_to_section,
            bridges,
            pier: None,
            pier_connected: false,
        }))
}

fn grade_options(settings: &TownSettings, input: &TownInput) -> RoadGradeOptions {
    let config = settings
        .roads
        .expect("street layout requires configured roads");
    RoadGradeOptions {
        min_height: input.sea_level + settings.min_dry_height,
        max_grade: config.max_grade,
        max_cut: config.max_cut,
        shoulder: config.shoulder_width(),
        sample_spacing: settings
            .sample_spacing
            .min(input.terrain.spacing * 0.5)
            .max(0.25),
    }
}

fn grade_complete_access(
    plan: &Plan,
    mut eligible: Vec<bool>,
    options: RoadGradeOptions,
    terrain: &impl Fn(Vec2) -> Option<f32>,
    cancelled: &dyn Fn() -> bool,
) -> Result<(RoadNetwork, Vec<usize>), TownError> {
    let mut surviving = eligible.clone();
    disable_incomplete_access(plan, &surviving, &mut eligible);
    loop {
        let edge_to_section: Vec<_> = eligible
            .iter()
            .enumerate()
            .filter_map(|(section, &enabled)| enabled.then_some(section))
            .collect();
        let edges: Vec<_> = edge_to_section
            .iter()
            .map(|&section| plan.sections[section].edge)
            .collect();
        let roads = grade_roads(&plan.nodes, &edges, options, terrain);
        if cancelled() {
            return Err(TownError::Cancelled);
        }
        surviving.fill(false);
        for strip in &roads.strips {
            surviving[edge_to_section[strip.source]] = true;
        }
        if !disable_incomplete_access(plan, &surviving, &mut eligible) {
            return Ok((roads, edge_to_section));
        }
        // A missing link changes junction width and therefore the allowed grade
        // of nearby streets. Retry eligible ring sections against the new junctions.
    }
}

fn disable_incomplete_access(plan: &Plan, surviving: &[bool], eligible: &mut [bool]) -> bool {
    let mut on_ring = vec![false; plan.nodes.len()];
    for (section, &kept) in plan.sections.iter().zip(surviving) {
        if kept && section.ring.is_some() {
            on_ring[section.edge.start] = true;
            on_ring[section.edge.end] = true;
        }
    }
    let mut changed = false;
    for route in plan
        .routes
        .iter()
        .filter(|route| !matches!(route.kind, RouteKind::Ring(_)))
    {
        let sections = route.sections.clone();
        let from = plan.sections[sections.start].edge.start;
        let to = plan.sections[sections.end - 1].edge.end;
        let complete = on_ring[from]
            && (matches!(route.kind, RouteKind::Exit(_) | RouteKind::Pier(_)) || on_ring[to])
            && surviving[sections.clone()].iter().all(|&kept| kept);
        if !complete {
            let requested = &mut eligible[sections];
            changed |= requested.iter().any(|&enabled| enabled);
            requested.fill(false);
        }
    }
    changed
}

fn connected_to_centre(
    roads: &RoadNetwork,
    bridges: &[StreetBridge],
    plan: &Plan,
    roots: impl Iterator<Item = usize>,
) -> Vec<Option<usize>> {
    let mut components = vec![None; plan.nodes.len()];
    let mut adjacent = vec![Vec::new(); plan.nodes.len()];
    for [a, b] in roads
        .strips
        .iter()
        .map(|strip| [strip.start, strip.end])
        .chain(bridges.iter().map(|bridge| bridge.nodes))
    {
        adjacent[a].push(b);
        adjacent[b].push(a);
    }
    let mut pending = Vec::new();
    for root in roots {
        if components[root].is_some() {
            continue;
        }
        components[root] = Some(root);
        pending.push(root);
        while let Some(node) = pending.pop() {
            for &next in &adjacent[node] {
                if components[next].is_none() {
                    components[next] = Some(root);
                    pending.push(next);
                }
            }
        }
    }
    let mut reach = vec![0.; plan.nodes.len()];
    for strip in &roads.strips {
        if let Some(root) = components[strip.start] {
            reach[root] += plan.nodes[strip.start].distance(plan.nodes[strip.end]);
        }
    }
    components
        .into_iter()
        .map(|root| root.filter(|&root| reach[root] >= 8. - 0.001))
        .collect()
}

fn bridge_candidates(
    plan: &Plan,
    roads: &RoadNetwork,
    edge_to_section: &[usize],
    river_sections: &[bool],
    input: &TownInput,
    settings: &TownSettings,
) -> Vec<StreetBridge> {
    if input.disable_bridges {
        return Vec::new();
    }
    let mut graded = vec![None; plan.sections.len()];
    for strip in &roads.strips {
        graded[edge_to_section[strip.source]] = Some(strip);
    }
    plan.routes
        .iter()
        .flat_map(|route| {
            let states = &river_sections[route.sections.clone()];
            let graded = &graded[route.sections.clone()];
            states
                .chunk_by(|a, b| a == b)
                .scan(0, |first, chunk| {
                    let start = *first;
                    *first += chunk.len();
                    Some((chunk[0], start, *first))
                })
                .filter_map(move |(river, start, after)| {
                    if !river || start == 0 || after == states.len() {
                        return None;
                    }
                    let from = graded[start - 1]?;
                    let to = graded[after]?;
                    Some(StreetBridge {
                        nodes: [from.end, to.start],
                        candidate: plausible_bridge(from, to, input, settings)?,
                    })
                })
        })
        .collect()
}

fn plausible_bridge(
    from: &RoadStrip,
    to: &RoadStrip,
    input: &TownInput,
    settings: &TownSettings,
) -> Option<BridgeCandidate> {
    let a = from.stations.last()?;
    let b = to.stations.first()?;
    if input.bridge_exclusions.iter().any(|&[p, q]| {
        let p = Vec2::from_array(p);
        let q = Vec2::from_array(q);
        let near = |u: Vec2, v: Vec2| u.distance_squared(v) <= 0.75 * 0.75;
        near(a.point, p) && near(b.point, q) || near(a.point, q) && near(b.point, p)
    }) {
        return None;
    }
    let length = a.point.distance(b.point);
    let width = from.half_width.min(to.half_width) * 2.;
    if length < width || length > 50. || (b.height - a.height).abs() / length > 0.12 {
        return None;
    }
    let channel = crossed_channel(a.point, b.point, input)?;
    // A wet gap may follow the coastline. Every low sample along a plausible
    // crossing must lie on a river corridor rather than in open water.
    let (a0, _) = strip_ends(from);
    let (_, b1) = strip_ends(to);
    if a0.distance(a.point) < 2. || b1.distance(b.point) < 2. {
        return None;
    }
    for step in 0..=32_u16 {
        let point = a.point.lerp(b.point, f32::from(step) / 32.);
        let low =
            input.terrain.sample(point.x, point.y)? <= input.sea_level + settings.min_dry_height;
        if low && !placement::touches_river(&corridor(point, point, 0.05, 0.05), input, 0.) {
            return None;
        }
    }
    let request = BridgeRequest {
        start: [a.point.x, a.point.y, a.height],
        end: [b.point.x, b.point.y, b.height],
        start_heading: Some((a.point - a0).try_normalize()?.to_array()),
        end_heading: Some((b1 - b.point).try_normalize()?.to_array()),
        width,
        surface: BridgeSurface::Paved,
        kind: BridgeKind::River,
        channel: Some(channel),
    };
    fit_bridge(&request, |point| input.terrain.sample(point.x, point.y)).ok()?;
    Some(BridgeCandidate {
        from: request.start,
        to: request.end,
        width,
        start_heading: request.start_heading,
        end_heading: request.end_heading,
    })
}

fn crossed_channel(from: Vec2, to: Vec2, input: &TownInput) -> Option<BridgeChannel> {
    let deck = to - from;
    let mut crossing: Option<BridgeChannel> = None;
    for river in &input.rivers {
        for (index, segment) in river.points.windows(2).enumerate() {
            let a = Vec2::from_array(segment[0]);
            let offset = a - from;
            let channel = Vec2::from_array(segment[1]) - a;
            let cross = deck.perp_dot(channel);
            if cross.abs() < 0.0001 {
                continue;
            }
            let along_deck = offset.perp_dot(channel) / cross;
            let along_channel = offset.perp_dot(deck) / cross;
            if !(0. ..=1.).contains(&along_deck) || !(0. ..=1.).contains(&along_channel) {
                continue;
            }
            let point = from + deck * along_deck;
            if cross.abs() < 0.5 * deck.length() * channel.length()
                || crossing
                    .is_some_and(|previous| Vec2::from_array(previous.center).distance(point) > 0.2)
            {
                return None;
            }
            let width =
                river.width(index) + (river.width(index + 1) - river.width(index)) * along_channel;
            crossing = Some(BridgeChannel {
                center: point.to_array(),
                direction: channel.normalize().to_array(),
                half_width: width * 0.5,
                // The planning grid only gives a lower bound. Runtime fits to the island's hydraulic surface.
                water_height: input.terrain.sample(point.x, point.y)?.max(input.sea_level),
            });
        }
    }
    crossing
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::town::{HeightGrid, RiverPolyline};
    use motu::TownProtectedTerrain;

    fn dry_land() -> TownInput {
        TownInput {
            tile_seed: 11,
            sea_level: 0.,
            terrain: HeightGrid {
                origin: [-100., -100.],
                spacing: 2.,
                width: 101,
                height: 101,
                heights: vec![10.; 101 * 101],
            },
            bridge_exclusions: Vec::new(),
            disable_bridges: false,
            protected_terrain: Vec::new(),
            rivers: Vec::new(),
        }
    }

    fn settings() -> TownSettings {
        TownSettings {
            roads: Some(TownRoadSettings::default()),
            ..TownSettings::default()
        }
    }

    fn bounds() -> BoxCollider {
        BoxCollider {
            min: [-5., -5., 0.],
            max: [5., 5., 0.],
        }
    }

    #[test]
    fn pier_approach_is_straight_and_part_of_the_frontage_network() {
        use motu::{
            Vec3,
            piers::{PierBerth, PierLayout},
        };

        let input = dry_land();
        let settings = settings();
        let streets = layout(
            bounds(),
            PlacementPose::default(),
            &settings,
            &input,
            &[],
            1,
            &|| false,
        )
        .unwrap()
        .unwrap();
        let root = streets.inner_strips().next().unwrap().start;
        let pier = PierLayout {
            shore: Vec2::new(12., -66.),
            start: Vec3::new(12., -60., 10.),
            end: Vec2::new(12., -110.),
            axis: Vec2::NEG_Y,
            deck_height: 1.2,
            width: 4.5,
            berth_side: 1.,
            berth: PierBerth {
                position: Vec3::new(22., -90., 0.),
                approach: Vec3::new(22., -130., 0.),
                heading: Vec2::Y,
                min_depth: 5.,
                length: 42.,
                width: 16.,
            },
        };
        let rejected = PierLayout {
            shore: pier.shore - Vec2::Y,
            ..pier
        };
        let candidates = [rejected, pier].into_iter().map(|layout| {
            let land = layout.land_clearance();
            let footprint = crate::town::ClearanceRect {
                centre: land.centre,
                half_extents: land.half_extents,
                yaw: land.yaw,
            };
            PierRoad {
                start: layout.start,
                axis: layout.axis,
                footprint,
                layout: Some(layout),
                reservations: &[],
            }
        });
        let mut rejected_routes = 0;
        let streets = streets
            .with_pier(
                root,
                candidates,
                &settings,
                &input,
                &|| false,
                |trial, _| {
                    if trial.pier.unwrap().shore == rejected.shore {
                        rejected_routes += 1;
                        return None;
                    }
                    Some(trial)
                },
            )
            .unwrap()
            .expect("straight route to the open shore");
        assert!((1..=8).contains(&rejected_routes));
        assert_eq!(streets.pier.unwrap().shore, pier.shore);
        let route = streets.plan.routes.last().unwrap();
        assert!(matches!(route.kind, RouteKind::Pier(0)));
        let start = streets.plan.nodes[streets.plan.sections[route.sections.start].edge.start];
        let end = pier.start.truncate();
        for section in &streets.plan.sections[route.sections.clone()] {
            let point = streets.plan.nodes[section.edge.end];
            assert!((end - start).normalize().perp_dot(point - start).abs() < 0.001);
        }
        let finished = streets.finish(root);
        assert!(finished.network.validate().is_ok());
        assert!(finished.network.surface_height(end).is_some());
        assert!(
            finished.rows[0]
                .iter()
                .any(|row| row.end.distance(end) < 0.001)
        );
        assert!(
            super::super::field_rows(&finished.network)
                .iter()
                .any(|row| row.end.distance(end) < 0.001)
        );
        assert!(!finished.exits.iter().any(|exit| {
            Vec2::from_array([exit.position[0], exit.position[1]]).distance(end) < 0.001
        }));
    }

    #[test]
    fn squares_share_nodes_with_four_access_roads_even_when_wide() {
        let input = dry_land();
        let settings = TownSettings {
            roads: Some(TownRoadSettings {
                half_width: 4.,
                access_half_width: 6.,
                ..TownRoadSettings::default()
            }),
            ..settings()
        };
        let streets = layout(
            bounds(),
            PlacementPose::default(),
            &settings,
            &input,
            &[],
            2,
            &|| false,
        )
        .unwrap()
        .unwrap();
        let initial_sections = streets.roads.strips.len();
        let root = streets.inner_strips().next().unwrap().start;
        let (_, inner) = plan(bounds(), settings.roads.unwrap(), 2).unwrap();
        let Streets {
            network: roads,
            bridges,
            exits,
            curb_exits,
            ..
        } = streets.finish(root);
        assert_eq!(roads.strips.len(), initial_sections);
        assert!(bridges.is_empty());
        assert!(roads.validate().is_ok());
        let intersections = roads
            .junctions
            .iter()
            .filter(|junction| junction.square_axis.is_some())
            .count();
        assert_eq!(
            intersections, 16,
            "four corners and four junctions per square"
        );
        let config = settings.roads.unwrap();
        assert_eq!(exits.len(), DIRECTIONS.len());
        let corners = super::super::clear_curb_exits(
            curb_exits,
            [0.; 2],
            &roads,
            &[],
            &[],
            &input,
            &settings,
        );
        let corner_radius = inner + config.ring_spacing + config.street_half_width();
        assert_eq!(corners.len(), 4);
        for corner in corners {
            let point = Vec2::new(corner.position[0], corner.position[1]);
            assert!(point.abs().distance(Vec2::splat(corner_radius)) < 0.001);
            assert!(
                point
                    .normalize()
                    .distance(Vec2::from_array(corner.direction))
                    < 0.001
            );
            assert!(roads.surface_height(point).is_some());
        }
        for (axis, exit) in DIRECTIONS.into_iter().zip(exits) {
            let [x, y, height] = exit.position;
            assert!(Vec2::from_array(exit.direction).distance(axis) < 0.001);
            assert!(Vec2::new(x, y).distance(axis * (inner + config.ring_spacing * 1.60)) < 0.001);
            assert!((exit.half_width - config.access_road_half_width()).abs() < 0.001);
            assert!((roads.surface_height(Vec2::new(x, y)).unwrap() - height).abs() < 0.001);
            assert!(
                roads.surface_height(axis * (inner - 4.05)).is_none(),
                "junctions stay outside the cathedral square"
            );
            assert!(
                roads.surface_height(axis * (inner + 36.)).is_some(),
                "street continues beyond the squares"
            );
        }
    }

    #[test]
    fn interrupted_outer_ring_offers_exposed_ends_alongside_cross_streets() {
        let mut input = dry_land();
        let settings = settings();
        let config = settings.roads.unwrap();
        let (_, inner) = plan(bounds(), config, 2).unwrap();
        let outer = inner + config.ring_spacing;
        let blocked = Vec2::new(outer, outer * 0.5);
        input.protected_terrain.push(TownProtectedTerrain {
            min: (blocked - 0.1).to_array(),
            max: (blocked + 0.1).to_array(),
        });
        let layout = layout(
            bounds(),
            PlacementPose::default(),
            &settings,
            &input,
            &[],
            2,
            &|| false,
        )
        .unwrap()
        .unwrap();
        let root = layout.inner_strips().next().unwrap().start;
        let streets = layout.finish(root);
        assert_eq!(streets.exits.len(), 4);
        let exits = super::super::clear_curb_exits(
            streets.curb_exits,
            [0.; 2],
            &streets.network,
            &[],
            &[],
            &input,
            &settings,
        );
        let toward_gap = |exit: &TownRoadExit| {
            let [x, y, _] = exit.position;
            (x - outer).abs() < 0.001 && (y - blocked.y) * exit.direction[1] < 0.
        };
        assert_eq!(exits.iter().filter(|exit| toward_gap(exit)).count(), 2);
        assert_eq!(
            exits
                .iter()
                .filter(|exit| Vec2::from_array(exit.direction).dot(Vec2::X) > 0.999)
                .count(),
            2,
            "both dead ends can turn out of town"
        );
    }

    #[test]
    fn missing_exits_offer_only_clear_departures_from_the_graded_outer_curb() {
        let mut input = dry_land();
        let settings = settings();
        let config = settings.roads.unwrap();
        let (_, inner) = plan(bounds(), config, 2).unwrap();
        let outer = inner + config.ring_spacing;
        for axis in DIRECTIONS {
            let tip = axis * (outer + config.ring_spacing * 0.6);
            input.protected_terrain.push(TownProtectedTerrain {
                min: (tip - 0.1).to_array(),
                max: (tip + 0.1).to_array(),
            });
        }
        let layout = layout(
            bounds(),
            PlacementPose::default(),
            &settings,
            &input,
            &[],
            2,
            &|| false,
        )
        .unwrap()
        .unwrap();
        let root = layout.inner_strips().next().unwrap().start;
        let streets = layout.finish(root);
        assert!(streets.exits.is_empty());
        let curb_radius = outer + config.street_half_width();
        let occupied = crate::town::ClearanceRect {
            centre: [-curb_radius - 2., 0.],
            half_extents: [2., outer + 1.],
            yaw: 0.,
        };
        let exits = super::super::clear_curb_exits(
            CurbExits {
                ring: Vec::new(),
                fallback: streets.curb_exits.fallback,
            },
            [0.; 2],
            &streets.network,
            &[occupied],
            &[],
            &input,
            &settings,
        );
        assert_eq!(exits.len(), 3);
        for exit in exits {
            let [x, y, height] = exit.position;
            let point = Vec2::new(x, y);
            let outward = Vec2::from_array(exit.direction);
            assert!(outward.dot(Vec2::NEG_X) < 0.01);
            assert!((outward.dot(point) - curb_radius).abs() < 0.001);
            assert!((streets.network.surface_height(point).unwrap() - height).abs() < 0.001);
            assert!(streets.network.surface_height(point + outward).is_none());
        }
    }

    #[test]
    fn cross_road_is_omitted_when_a_span_or_destination_fails() {
        let config = TownRoadSettings {
            ring_spacing: 36.,
            ..TownRoadSettings::default()
        };
        let settings = TownSettings {
            roads: Some(config),
            ..settings()
        };
        let (_, inner) = plan(bounds(), config, 2).unwrap();
        let outer = inner + config.ring_spacing;
        let middle = f32::midpoint(inner, outer);
        let mut river = dry_land();
        river.rivers.push(RiverPolyline {
            points: vec![[middle, -4.], [middle, 4.]],
            widths: vec![1., 1.],
            join: None,
        });
        let mut cut = dry_land();
        for offset in [-2., 0., 2.] {
            // HeightGrid starts at -100 m with 2 m cells. A deep dip is visible
            // to grading but has no river or protected area prefilter.
            let x = (middle * 0.5).round() + offset * 0.5;
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let cell = (50. + x) as usize;
            cut.terrain.heights[50 * cut.terrain.width + cell] = -1.;
        }
        let mut missing_junction = dry_land();
        for y in [-10., 10.] {
            missing_junction
                .protected_terrain
                .push(TownProtectedTerrain {
                    min: [outer - 0.5, y - 0.5],
                    max: [outer + 0.5, y + 0.5],
                });
        }
        for (label, input) in [
            ("river", river),
            ("grade", cut),
            ("junction", missing_junction),
        ] {
            let streets = layout(
                bounds(),
                PlacementPose::default(),
                &settings,
                &input,
                &[],
                2,
                &|| false,
            )
            .unwrap()
            .unwrap();
            let root = streets.inner_strips().next().unwrap().start;
            let roads = streets.finish(root).network;
            roads.validate().unwrap();
            for x in [inner + 7., middle, outer - 7.] {
                assert!(
                    roads.surface_height(Vec2::new(x, 0.)).is_none(),
                    "{label} left a cross road stub at {x}"
                );
            }
            assert!(
                roads.surface_height(Vec2::new(0., middle)).is_some(),
                "{label} removed an unblocked crossing"
            );
            assert!(
                roads
                    .junctions
                    .iter()
                    .all(|junction| junction.point.distance(Vec2::new(inner, 0.)) > 0.001),
                "{label} left junction paving after the crossing was removed"
            );
        }
    }

    fn river_valley() -> TownInput {
        let mut input = dry_land();
        input.rivers.push(RiverPolyline {
            points: vec![[16., 100.], [16., -100.]],
            widths: vec![4., 4.],
            join: None,
        });
        for row in input.terrain.heights.chunks_exact_mut(input.terrain.width) {
            for (column, height) in (0_u16..).zip(row) {
                let x = input.terrain.origin[0] + f32::from(column) * input.terrain.spacing;
                // A four-metre bed with sloping banks up to the two graded roads.
                *height = ((x - 16.).abs() - 2.).clamp(0., 8.) + 2.;
            }
        }
        input
    }

    fn valley_streets(input: &TownInput) -> Streets {
        let settings = settings();
        let streets = layout(
            bounds(),
            PlacementPose::default(),
            &settings,
            input,
            &[],
            2,
            &|| false,
        )
        .unwrap()
        .unwrap();
        let root = streets
            .inner_strips()
            .find(|strip| strip_ends(strip).0.x < 0.)
            .unwrap()
            .start;
        streets.finish(root)
    }

    #[test]
    fn river_bridges_join_both_graded_banks_and_preserve_the_channel_gap() {
        let streets = valley_streets(&river_valley());
        let roads = &streets.network;
        roads.validate().unwrap();
        assert_eq!(streets.exits.len(), 4, "the far bank exit is reachable");
        assert!(!streets.bridges.is_empty());
        for bridge in streets.bridges {
            let start = Vec2::new(bridge.from[0], bridge.from[1]);
            let end = Vec2::new(bridge.to[0], bridge.to[1]);
            let direction = (end - start).normalize();
            assert!((start.x - 16.) * (end.x - 16.) < 0.);
            assert!(roads.surface_height(start.lerp(end, 0.5)).is_none());
            for (landing, heading, at_start) in [
                (bridge.from, bridge.start_heading, false),
                (bridge.to, bridge.end_heading, true),
            ] {
                assert!(Vec2::from_array(heading.unwrap()).distance(direction) < 0.001);
                assert!(roads.strips.iter().any(|strip| {
                    let station = if at_start {
                        strip.stations.first()
                    } else {
                        strip.stations.last()
                    }
                    .unwrap();
                    station.point.distance(Vec2::new(landing[0], landing[1])) < 0.001
                        && (station.height - landing[2]).abs() < 0.001
                        && (strip.half_width * 2. - bridge.width).abs() < 0.001
                }));
            }
        }
    }

    #[test]
    fn exact_fit_rejections_prune_the_far_bank_only_when_its_last_crossing_is_lost() {
        let mut input = river_valley();
        let streets = valley_streets(&input);
        assert_eq!(streets.bridges.len(), 2);
        for bridge in streets.bridges {
            // Road orientation can reverse on the next trial; tolerate sub-metre landing rounding.
            input.bridge_exclusions.push([
                [bridge.to[0] + 0.5, bridge.to[1]],
                [bridge.from[0], bridge.from[1] - 0.5],
            ]);
            let next = valley_streets(&input);
            assert_eq!(next.bridges.len(), 2 - input.bridge_exclusions.len());
            assert_eq!(
                next.exits.len(),
                if next.bridges.is_empty() { 3 } else { 4 }
            );
        }
        let rejected = valley_streets(&input);
        assert!(
            rejected
                .network
                .strips
                .iter()
                .flat_map(|strip| &strip.stations)
                .all(|station| station.point.x < 16.)
        );
        input.bridge_exclusions.clear();
        input.disable_bridges = true;
        let fallback = valley_streets(&input);
        assert!(fallback.bridges.is_empty());
        assert_eq!(fallback.network, rejected.network);
    }

    #[test]
    fn protected_channel_excludes_bridges_and_unreachable_roads() {
        let mut input = river_valley();
        input.protected_terrain.push(TownProtectedTerrain {
            min: [15., -100.],
            max: [17., 100.],
        });
        let streets = valley_streets(&input);
        assert!(streets.bridges.is_empty());
        assert!(
            streets
                .network
                .strips
                .iter()
                .flat_map(|strip| &strip.stations)
                .all(|station| station.point.x < 16.)
        );
    }

    #[test]
    fn a_meander_that_returns_to_the_same_bank_is_no_bridge() {
        let mut input = dry_land();
        input.rivers.push(RiverPolyline {
            points: vec![[5., -10.], [5., 10.], [-5., 10.], [-5., -10.]],
            widths: Vec::new(),
            join: None,
        });
        assert!(crossed_channel(Vec2::new(-10., 0.), Vec2::new(10., 0.), &input).is_none());
    }
}
