//! Ships leave the south coast through a surveyed, continuous ribbon of water.

#[cfg(test)]
mod tests;

use std::{cmp::Ordering, collections::BinaryHeap, collections::HashMap};

use super::{MIN_DEPTH, inside, stations};
use crate::Vec2;

// The 34 × 12 m hull reaches 7.5 m across the tangent at 5° of yaw.
// Allow 1 m of tracking error and 3 m for the sweep around a 53 m bend.
const HALF_WIDTH: f32 = 13.;
const BED_DEPTH: f32 = 6.5;
// Keep the surveyed ribbon on the plateau after two-metre terrain refinement.
const PLATEAU: f32 = HALF_WIDTH + 2.25;
const CUT_RADIUS: f32 = PLATEAU + 5.;
const SIDE_SETBACK: f32 = 34.;
const OTHER_SETBACK: f32 = 24.;
const OPEN_REACH: f32 = 64.;
const RELEASE_DISTANCE: f32 = 10.;
const LATERAL_REACH: f32 = 300.;
const STEP_LENGTH: f32 = 14.;
const BEARING_STEP: f32 = std::f32::consts::PI / 12.;
const MAX_BEARING: i8 = 4;
const STATE_CELL: f32 = 7.;
const SURVEY_STEP: f32 = 1.;
const SEARCH_STEP: f32 = 4.;
const WAYPOINT_STEP: f32 = 4.;
const MAX_EXPANSIONS: usize = 9_000;
const MAX_RETRIES: usize = 5;
const MAX_ESTIMATED_CUT: f32 = 24_000.;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DredgedChannel {
    sea_level: f32,
    route: Vec<Leg>,
    release_waypoints: Vec<Vec2>,
    cuts: Vec<Cut>,
    bounds: Option<[Vec2; 2]>,
    cost: Cost,
}

impl DredgedChannel {
    /// Course from the basin through the bends and into the clear final reach.
    pub(crate) fn release_waypoints(&self) -> &[Vec2] {
        &self.release_waypoints
    }

    pub(crate) fn excavation_bounds(&self) -> Option<[Vec2; 2]> {
        self.bounds
    }

    /// Approximate excavation in cubic metres for comparing candidate routes.
    pub(crate) fn excavation_cost(&self) -> f32 {
        self.cost.excavation
    }

    /// The local refinement broad phase follows the channel, including bank tapers.
    pub(crate) fn excavation_overlaps(&self, min: Vec2, max: Vec2, padding: f32) -> bool {
        let (min, max) = (min - padding, max + padding);
        self.bounds.is_some_and(|bounds| overlaps(bounds, min, max))
            && self.cuts.iter().any(|cut| overlaps(cut.bounds, min, max))
    }

    pub(crate) fn bed_height(&self, point: Vec2, existing: f32) -> f32 {
        let target = self.sea_level - BED_DEPTH;
        if existing >= self.sea_level
            || existing <= target
            || self.bounds.is_none_or(|bounds| !inside(point, bounds))
        {
            return existing;
        }
        let blend = self
            .cuts
            .iter()
            .filter(|cut| inside(point, cut.bounds))
            .map(|cut| cut.blend(point))
            .fold(0., f32::max);
        (target - existing).mul_add(blend, existing)
    }

    /// Verify the installed surface across the entire course, through the south edge.
    pub(crate) fn certify(&self, sample: &(impl Fn(Vec2) -> Option<f32> + ?Sized)) -> bool {
        let limit = self.sea_level - MIN_DEPTH;
        self.route.iter().all(|leg| {
            leg.ribbon(HALF_WIDTH, SURVEY_STEP, |point| {
                sample(point).is_some_and(|bed| bed.is_finite() && bed <= limit)
            })
        })
    }
}

/// Fit from the basin or a previously surveyed harbour mouth. A pre-staged
/// basin may be included in `sample` near the inlet. The outlet uses the full
/// cross-section of the naturally deep south edge. `cut_allowed` protects
/// existing terrain features from the excavation.
pub(crate) fn plan_channel(
    start: Vec2,
    outward: Vec2,
    sea_level: f32,
    bounds: [Vec2; 2],
    sample: &(impl Fn(Vec2) -> Option<f32> + ?Sized),
    cut_allowed: &(impl Fn(Vec2) -> bool + ?Sized),
) -> Option<DredgedChannel> {
    let [min, max] = bounds;
    let bearing = outward.x.atan2(-outward.y);
    if !sea_level.is_finite()
        || !min.is_finite()
        || !max.is_finite()
        || !min.cmplt(max).all()
        || !inside(start, bounds)
        || start.y - min.y < OPEN_REACH
        || !outward.is_finite()
        || outward.length_squared() < f32::EPSILON
        || !bearing.is_finite()
        || bearing.abs() > f32::from(MAX_BEARING) * BEARING_STEP
    {
        return None;
    }
    let survey = ChannelSurvey {
        sea_level,
        bounds,
        sample,
        cut_allowed,
    };
    let initial = Pose {
        point: start,
        bearing,
    };

    let direct = direct_route(initial, min.y).and_then(|route| survey.finish(route, false).ok());
    if let Some((plan, true)) = direct {
        return Some(plan);
    }

    direct
        .into_iter()
        .map(|(plan, _)| plan)
        .chain(search_alternatives(&survey, initial, false))
        .min_by(|a, b| a.cost.cmp(b.cost))
        .or_else(|| search_alternatives(&survey, initial, true))
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Pose {
    point: Vec2,
    // Zero is south and positive angles turn east.
    bearing: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Leg {
    start: Pose,
    end_bearing: f32,
    length: f32,
}

impl Leg {
    fn bend(self) -> f32 {
        self.end_bearing - self.start.bearing
    }

    fn at(self, distance: f32) -> Pose {
        let fraction = distance / self.length;
        let half_bend = 0.5 * self.bend() * fraction;
        let bearing = self.start.bearing + half_bend;
        let chord = if half_bend.abs() < 1e-5 {
            distance
        } else {
            distance * half_bend.sin() / half_bend
        };
        Pose {
            point: self.start.point + direction(bearing) * chord,
            bearing: self.bend().mul_add(fraction, self.start.bearing),
        }
    }

    fn end(self) -> Pose {
        Pose {
            bearing: self.end_bearing,
            ..self.at(self.length)
        }
    }

    fn straight_south(self) -> bool {
        self.start.bearing == 0. && self.end_bearing == 0.
    }

    fn ribbon(self, half_width: f32, step: f32, mut visit: impl FnMut(Vec2) -> bool) -> bool {
        stations(0., self.length, step).all(|distance| {
            let position = self.at(distance);
            let across = direction(position.bearing).perp();
            stations(-half_width, half_width, step)
                .all(|offset| visit(position.point + across * offset))
        })
    }

    fn bounds(self) -> [Vec2; 2] {
        let start = self.start.point;
        let finish = self.end().point;
        // Southbound arcs are monotonic in y. A turn through zero bearing
        // reaches its extreme easting inside the arc.
        let extreme = if self.bend() == 0. {
            start
        } else {
            self.at(self.length * (-self.start.bearing / self.bend()).clamp(0., 1.))
                .point
        };
        [
            start.min(finish).min(extreme),
            start.max(finish).max(extreme),
        ]
    }

    fn distance_squared(self, point: Vec2) -> f32 {
        let start = self.start.point;
        if self.bend().abs() < 1e-5 {
            let axis = direction(self.start.bearing);
            let along = (point - start).dot(axis).clamp(0., self.length);
            return point.distance_squared(start + axis * along);
        }

        let radius = self.length / self.bend();
        let centre = start + direction(self.start.bearing).perp() * radius;
        let radial = point - centre;
        let normal = radial * radius.signum();
        let bearing = (-normal.y).atan2(-normal.x);
        let within_arc = bearing >= self.start.bearing.min(self.end_bearing)
            && bearing <= self.start.bearing.max(self.end_bearing);
        if within_arc {
            (radial.length() - radius.abs()).powi(2)
        } else {
            point
                .distance_squared(start)
                .min(point.distance_squared(self.end().point))
        }
    }
}

fn direction(bearing: f32) -> Vec2 {
    let (sin, cos) = bearing.sin_cos();
    Vec2::new(sin, -cos)
}

fn direct_route(initial: Pose, edge: f32) -> Option<Vec<Leg>> {
    let mut route = Vec::new();
    let mut pose = initial;
    if initial.bearing != 0. {
        let align = Leg {
            start: initial,
            end_bearing: 0.,
            length: STEP_LENGTH * (initial.bearing.abs() / BEARING_STEP).max(1.),
        };
        pose = align.end();
        route.push(align);
    }
    let length = pose.point.y - edge;
    if length < OPEN_REACH {
        return None;
    }
    route.push(Leg {
        start: pose,
        end_bearing: 0.,
        length,
    });
    Some(route)
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Cut {
    leg: Leg,
    bounds: [Vec2; 2],
}

impl Cut {
    fn new(leg: Leg) -> Self {
        let [min, max] = leg.bounds();
        let bounds = [min - CUT_RADIUS, max + CUT_RADIUS];
        Self { leg, bounds }
    }

    fn blend(self, point: Vec2) -> f32 {
        let distance = self.leg.distance_squared(point).sqrt();
        let scale = ((CUT_RADIUS - distance) / (CUT_RADIUS - PLATEAU)).clamp(0., 1.);
        scale * scale * (3. - 2. * scale)
    }
}

struct ChannelSurvey<'a, S: ?Sized, A: ?Sized> {
    sea_level: f32,
    bounds: [Vec2; 2],
    sample: &'a S,
    cut_allowed: &'a A,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Cost {
    excavation: f32,
    travel: f32,
}

impl Cost {
    fn cmp(self, other: Self) -> Ordering {
        self.excavation
            .total_cmp(&other.excavation)
            .then_with(|| self.travel.total_cmp(&other.travel))
    }

    fn plus(self, other: Self) -> Self {
        Self {
            excavation: self.excavation + other.excavation,
            travel: self.travel + other.travel,
        }
    }
}

impl<S, A> ChannelSurvey<'_, S, A>
where
    S: Fn(Vec2) -> Option<f32> + ?Sized,
    A: Fn(Vec2) -> bool + ?Sized,
{
    fn depth(&self, point: Vec2) -> Option<f32> {
        // Floating-point construction of an exact edge can be a few ulps out.
        let closest = point.clamp(self.bounds[0], self.bounds[1]);
        if point.distance_squared(closest) > 1e-8 {
            return None;
        }
        let height = (self.sample)(closest)?;
        (height.is_finite() && height < self.sea_level).then_some(self.sea_level - height)
    }

    fn survey_leg(&self, leg: Leg, dredge: bool, step: f32) -> Option<Cost> {
        let mut soundings = 0.;
        let mut deficit = 0.;
        let mut needs_cut = false;
        if !leg.ribbon(HALF_WIDTH, step, |point| {
            let Some(depth) = self.depth(point) else {
                return false;
            };
            if depth < MIN_DEPTH {
                if !dredge {
                    return false;
                }
                needs_cut = true;
            }
            deficit += (BED_DEPTH - depth).max(0.);
            soundings += 1.;
            true
        }) {
            return None;
        }
        let mean_deficit = deficit / soundings;
        let excavation = if needs_cut {
            let cut = Cut::new(leg);
            self.check_cut(cut, step)?;
            mean_deficit * (2. * PLATEAU) * leg.length
        } else {
            0.
        };
        let travel = leg.length * (1. + mean_deficit * 0.2) + leg.bend().abs() * 4.;
        Some(Cost { excavation, travel })
    }

    fn check_cut(&self, cut: Cut, step: f32) -> Option<()> {
        let [min, max] = self.bounds;
        let [first, last] = cut.bounds;
        let inner = [
            min + Vec2::new(SIDE_SETBACK, OPEN_REACH),
            max - Vec2::new(SIDE_SETBACK, OTHER_SETBACK),
        ];
        if !inside(first, inner) || !inside(last, inner) {
            return None;
        }
        let clear = stations(first.y, last.y, step).all(|y| {
            stations(first.x, last.x, step).all(|x| {
                let point = Vec2::new(x, y);
                cut.leg.distance_squared(point) >= CUT_RADIUS * CUT_RADIUS
                    || ((self.cut_allowed)(point) && self.depth(point).is_some())
            })
        });
        clear.then_some(())
    }

    fn finish(&self, route: Vec<Leg>, dredge: bool) -> Result<(DredgedChannel, bool), Leg> {
        let mut bounds = None;
        let mut cuts = Vec::new();
        let mut cost = Cost::default();
        let mut start_of_tail = None;
        let mut deep = true;

        for (index, &leg) in route.iter().enumerate() {
            let final_leg = index + 1 == route.len();
            let stage = self
                .survey_leg(leg, dredge && !final_leg, SURVEY_STEP)
                .ok_or(leg)?;
            cost = cost.plus(stage);
            if stage.excavation > 0. {
                let cut = Cut::new(leg);
                bounds = Some(bounds.map_or(cut.bounds, |prior: [Vec2; 2]| {
                    [prior[0].min(cut.bounds[0]), prior[1].max(cut.bounds[1])]
                }));
                cuts.push(cut);
            }
            if cost.excavation > MAX_ESTIMATED_CUT {
                return Err(leg);
            }
            deep &= stage.travel <= leg.length + leg.bend().abs() * 4.;
            if stage.excavation == 0. && leg.straight_south() {
                start_of_tail.get_or_insert(leg.start.point.y);
            } else {
                start_of_tail = None;
            }
        }

        let last = *route.last().expect("route always ends at the south edge");
        let mut natural_start = start_of_tail.ok_or(last)?;
        if let Some([min, _]) = bounds {
            natural_start = natural_start.min(min.y);
        }
        let release_y = natural_start - RELEASE_DISTANCE;
        if release_y < self.bounds[0].y + (OPEN_REACH - RELEASE_DISTANCE) {
            return Err(last);
        }
        let release_waypoints = waypoints(&route, release_y);
        let plan = DredgedChannel {
            sea_level: self.sea_level,
            route,
            release_waypoints,
            cuts,
            bounds,
            cost,
        };
        Ok((plan, deep))
    }
}

fn waypoints(route: &[Leg], release_y: f32) -> Vec<Vec2> {
    let mut points = vec![route[0].start.point];
    for &leg in route {
        let end = leg.end().point;
        let reached = end.y <= release_y;
        let distance = if reached {
            // Release is always on a straight southerly leg.
            leg.start.point.y - release_y
        } else {
            leg.length
        };
        points.extend(
            stations(0., distance, WAYPOINT_STEP)
                .skip(1)
                .map(|along| leg.at(along).point),
        );
        if reached {
            break;
        }
    }
    points
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Cell {
    east: i32,
    north: i32,
    bearing: i8,
}

#[allow(clippy::cast_possible_truncation)]
fn cell(pose: Pose, origin: Vec2) -> Cell {
    let scaled = (pose.point - origin) / STATE_CELL;
    Cell {
        east: scaled.x.round() as i32,
        north: scaled.y.round() as i32,
        bearing: (pose.bearing / BEARING_STEP).round() as i8,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Transition {
    at: Cell,
    next: i8,
}

impl Transition {
    #[allow(clippy::cast_possible_truncation)]
    fn new(leg: Leg, initial: Pose, edge: f32) -> Self {
        // A terminal straight is distinct from an ordinary fourteen-metre step.
        let next = if leg.straight_south() && leg.end().point.y <= edge + 0.001 {
            i8::MAX
        } else {
            (leg.end_bearing / BEARING_STEP).round() as i8
        };
        Self {
            at: cell(leg.start, initial.point),
            next,
        }
    }
}

struct Node {
    pose: Pose,
    parent: Option<(usize, Leg)>,
    cost: Cost,
}

struct Pending {
    index: usize,
    estimate: Cost,
}

impl PartialEq for Pending {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Pending {}

impl PartialOrd for Pending {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Pending {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .estimate
            .cmp(self.estimate)
            .then_with(|| other.index.cmp(&self.index))
    }
}

fn search_alternatives(
    survey: &ChannelSurvey<
        '_,
        impl Fn(Vec2) -> Option<f32> + ?Sized,
        impl Fn(Vec2) -> bool + ?Sized,
    >,
    initial: Pose,
    dredge: bool,
) -> Option<DredgedChannel> {
    // Search on sparse soundings, then check every retained leg at metre
    // spacing. A missed obstruction blocks that transition on the next pass.
    let mut excluded = Vec::new();
    let mut remaining = MAX_EXPANSIONS;
    let edge = survey.bounds[0].y;
    for _ in 0..MAX_RETRIES {
        let route = search(survey, initial, dredge, &excluded, &mut remaining)?;
        match survey.finish(route, dredge) {
            Ok((plan, _)) => return Some(plan),
            Err(leg) => excluded.push(Transition::new(leg, initial, edge)),
        }
    }
    None
}

fn search(
    survey: &ChannelSurvey<
        '_,
        impl Fn(Vec2) -> Option<f32> + ?Sized,
        impl Fn(Vec2) -> bool + ?Sized,
    >,
    initial: Pose,
    dredge: bool,
    excluded: &[Transition],
    remaining: &mut usize,
) -> Option<Vec<Leg>> {
    let edge = survey.bounds[0].y;
    let initial_cell = cell(initial, initial.point);
    let mut nodes = vec![Node {
        pose: initial,
        parent: None,
        cost: Cost::default(),
    }];
    let mut best = HashMap::from([(initial_cell, 0)]);
    let mut pending = BinaryHeap::from([Pending {
        index: 0,
        estimate: Cost {
            excavation: 0.,
            travel: initial.point.y - edge,
        },
    }]);

    while let Some(Pending { index, .. }) = pending.pop() {
        let Node { pose, cost, .. } = nodes[index];
        if pose.point.y <= edge + 0.001 {
            return Some(trace_route(&nodes, index));
        }
        let here = cell(pose, initial.point);
        if best.get(&here) != Some(&index) {
            continue;
        }
        *remaining = remaining.checked_sub(1)?;

        for leg in next_legs(pose, here.bearing, edge).into_iter().flatten() {
            let end = leg.end();
            if (end.point.x - initial.point.x).abs() > LATERAL_REACH
                || excluded.contains(&Transition::new(leg, initial, edge))
            {
                continue;
            }
            let terminal = end.point.y <= edge + 0.001;
            let goal = cell(end, initial.point);
            let Some(stage) = survey.survey_leg(leg, dredge && !terminal, SEARCH_STEP) else {
                continue;
            };
            let cost = cost.plus(stage);
            if cost.excavation > MAX_ESTIMATED_CUT
                || best
                    .get(&goal)
                    .is_some_and(|&prior| nodes[prior].cost.cmp(cost) != Ordering::Greater)
            {
                continue;
            }
            let next = nodes.len();
            best.insert(goal, next);
            nodes.push(Node {
                pose: end,
                parent: Some((index, leg)),
                cost,
            });
            pending.push(Pending {
                index: next,
                estimate: Cost {
                    excavation: cost.excavation,
                    travel: cost.travel + (end.point.y - edge).max(0.),
                },
            });
        }
    }
    None
}

fn next_legs(pose: Pose, bearing: i8, edge: f32) -> [Option<Leg>; 4] {
    let remaining = pose.point.y - edge;
    let terminal = (pose.bearing == 0.
        && (OPEN_REACH..=OPEN_REACH + 2. * STEP_LENGTH).contains(&remaining))
    .then_some(Leg {
        start: pose,
        end_bearing: 0.,
        length: remaining,
    });
    let steps = [bearing, bearing - 1, bearing + 1].map(|next| {
        let end_bearing = f32::from(next) * BEARING_STEP;
        let leg = Leg {
            start: pose,
            end_bearing,
            length: STEP_LENGTH,
        };
        (next.abs() <= MAX_BEARING
            && leg.bend().abs() <= BEARING_STEP + 1e-6
            && leg.end().point.y - edge >= OPEN_REACH)
            .then_some(leg)
    });
    [terminal, steps[0], steps[1], steps[2]]
}

fn trace_route(nodes: &[Node], mut index: usize) -> Vec<Leg> {
    let mut route = Vec::new();
    while let Some((previous, leg)) = nodes[index].parent {
        route.push(leg);
        index = previous;
    }
    route.reverse();
    route
}

fn overlaps([min, max]: [Vec2; 2], other_min: Vec2, other_max: Vec2) -> bool {
    min.cmple(other_max).all() && max.cmpge(other_min).all()
}
