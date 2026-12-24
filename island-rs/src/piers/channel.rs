//! Ships leave the south coast through a surveyed, continuous ribbon of water.

#[cfg(test)]
mod tests;
mod trace;

use std::{cmp::Ordering, collections::BinaryHeap, collections::HashMap};

use super::{MIN_DEPTH, inside, stations};
use crate::Vec2;
use trace::Guide;

// The 34 × 12 m hull reaches 7.5 m across the tangent at 5° of yaw.
// Allow 1 m of tracking error and 3 m for the sweep around a 53 m bend.
const STRAIGHT_HALF_WIDTH: f32 = 11.;
const BEND_HALF_WIDTH: f32 = 13.;
const BED_DEPTH: f32 = 6.5;
// Keep the surveyed ribbon on the plateau after two-metre terrain refinement.
const PLATEAU_MARGIN: f32 = 2.25;
const BANK_WIDTH: f32 = 5.;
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

    /// Approximate excavation in cubic metres for checking candidate routes.
    #[cfg(test)]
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
        self.route.iter().enumerate().all(|(index, leg)| {
            leg.ribbon(Width::on_route(&self.route, index), SURVEY_STEP, |point| {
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
    let initial = initial_pose(start, outward, sea_level, bounds, MAX_BEARING)?;
    let survey = ChannelSurvey {
        sea_level,
        bounds,
        sample,
        cut_allowed,
    };
    let direct =
        direct_route(initial, bounds[0].y).and_then(|route| survey.finish(route, false).ok());
    if let Some((plan, true)) = direct {
        return Some(plan);
    }

    direct
        .into_iter()
        .map(|(plan, _)| plan)
        .chain(search_alternatives(&survey, initial, false, None))
        .min_by(|a, b| a.cost.cmp(b.cost))
        .or_else(|| search_alternatives(&survey, initial, true, None))
}

/// Follow the sea survey out of a sheltered basin. The trace guides the
/// search only. The navigable course still has to pass the full survey.
pub(super) fn plan_traced_channel(
    start: Vec2,
    outward: Vec2,
    sea_level: f32,
    bounds: [Vec2; 2],
    sample: &(impl Fn(Vec2) -> Option<f32> + ?Sized),
    cut_allowed: &(impl Fn(Vec2) -> bool + ?Sized),
    trace: &[Vec2],
) -> Option<DredgedChannel> {
    let initial = initial_pose(start, outward, sea_level, bounds, trace::MAX_BEARING)?;
    let guide = Guide::new(trace)?;
    let survey = ChannelSurvey {
        sea_level,
        bounds,
        sample,
        cut_allowed,
    };
    search_alternatives(&survey, initial, true, Some(guide))
}

fn initial_pose(
    start: Vec2,
    outward: Vec2,
    sea_level: f32,
    bounds: [Vec2; 2],
    max_bearing: i8,
) -> Option<Pose> {
    let [min, max] = bounds;
    // Survey axes constructed from sin/cos can round a few ulps away
    // from their original grid angle. Don't turn that into a tiny bend.
    let mut bearing = outward.x.atan2(-outward.y);
    let grid = (bearing / BEARING_STEP).round() * BEARING_STEP;
    if (bearing - grid).abs() < 1e-6 {
        bearing = grid;
    }
    if !sea_level.is_finite()
        || !min.is_finite()
        || !max.is_finite()
        || !min.cmplt(max).all()
        || !inside(start, bounds)
        || start.y - min.y < OPEN_REACH
        || !outward.is_finite()
        || outward.length_squared() < f32::EPSILON
        || !bearing.is_finite()
        || bearing.abs() > f32::from(max_bearing) * BEARING_STEP
    {
        return None;
    }
    Some(Pose {
        point: start,
        bearing,
    })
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

    fn ribbon(self, width: Width, step: f32, mut visit: impl FnMut(Vec2) -> bool) -> bool {
        stations(0., self.length, step).all(|distance| {
            let position = self.at(distance);
            let across = direction(position.bearing).perp();
            let half_width = width.half_at(distance, self.length);
            stations(-half_width, half_width, step)
                .all(|offset| visit(position.point + across * offset))
        })
    }

    fn bounds(self) -> [Vec2; 2] {
        let start = self.start.point;
        let finish = self.end().point;
        let mut min = start.min(finish);
        let mut max = start.max(finish);
        // A turn through south has an interior x extremum. Rounding a
        // headland through due east or west can also have a y extremum.
        let sideways = std::f32::consts::FRAC_PI_2;
        for heading in [-sideways, 0., sideways] {
            if heading > self.start.bearing.min(self.end_bearing)
                && heading < self.start.bearing.max(self.end_bearing)
            {
                let extreme = self
                    .at(self.length * (heading - self.start.bearing) / self.bend())
                    .point;
                min = min.min(extreme);
                max = max.max(extreme);
            }
        }
        [min, max]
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
    if (bearing.abs() - std::f32::consts::FRAC_PI_2).abs() < f32::EPSILON {
        return Vec2::X * bearing.signum();
    }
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

/// Transition on the straight adjoining an arc, keeping the entire arc
/// wide. A single straight step between bends stays wide throughout.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Width {
    Straight,
    Wide,
    Widen,
    Narrow,
}

impl Width {
    fn on_route(route: &[Leg], index: usize) -> Self {
        let bends = |leg: &Leg| leg.bend() != 0.;
        let before = route[..index].last().is_some_and(bends);
        let after = route.get(index + 1).is_some_and(bends);
        match (before, after) {
            _ if bends(&route[index]) => Self::Wide,
            (true, true) => Self::Wide,
            (true, false) => Self::Narrow,
            (false, true) => Self::Widen,
            (false, false) => Self::Straight,
        }
    }

    fn half_at(self, along: f32, length: f32) -> f32 {
        let from_bend = match self {
            Self::Straight => return STRAIGHT_HALF_WIDTH,
            Self::Wide => return BEND_HALF_WIDTH,
            Self::Widen => length - along,
            Self::Narrow => along,
        };
        let t = (from_bend / STEP_LENGTH).clamp(0., 1.);
        BEND_HALF_WIDTH - (BEND_HALF_WIDTH - STRAIGHT_HALF_WIDTH) * smooth(t)
    }
}

fn smooth(t: f32) -> f32 {
    t * t * (3. - 2. * t)
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Cut {
    leg: Leg,
    width: Width,
    bounds: [Vec2; 2],
}

impl Cut {
    fn new(leg: Leg, width: Width) -> Self {
        let [min, max] = leg.bounds();
        let half = if width == Width::Straight {
            STRAIGHT_HALF_WIDTH
        } else {
            BEND_HALF_WIDTH
        };
        let radius = half + PLATEAU_MARGIN + BANK_WIDTH;
        let bounds = [min - radius, max + radius];
        Self { leg, width, bounds }
    }

    fn radius_at(self, point: Vec2) -> f32 {
        // Only a straight can taper, so its tangent gives the station.
        let along = match self.width {
            Width::Widen | Width::Narrow => (point - self.leg.start.point)
                .dot(direction(self.leg.start.bearing))
                .clamp(0., self.leg.length),
            _ => 0.,
        };
        self.width.half_at(along, self.leg.length) + PLATEAU_MARGIN + BANK_WIDTH
    }

    fn blend(self, point: Vec2) -> f32 {
        let distance = self.leg.distance_squared(point).sqrt();
        smooth(((self.radius_at(point) - distance) / BANK_WIDTH).clamp(0., 1.))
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

    fn survey_leg(&self, leg: Leg, width: Width, dredge: bool, step: f32) -> Option<Cost> {
        let mut soundings = 0.;
        let mut deficit = 0.;
        let mut needs_cut = false;
        if !leg.ribbon(width, step, |point| {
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
            let cut = Cut::new(leg, width);
            self.check_cut(cut, step)?;
            // A dredged taper spans one step. Its midpoint is its mean width.
            let plateau = width.half_at(0.5 * leg.length, leg.length) + PLATEAU_MARGIN;
            mean_deficit * (2. * plateau) * leg.length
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
                cut.leg.distance_squared(point) >= cut.radius_at(point).powi(2)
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
            let width = Width::on_route(&route, index);
            let stage = self
                .survey_leg(leg, width, dredge && !final_leg, SURVEY_STEP)
                .ok_or(leg)?;
            cost = cost.plus(stage);
            if stage.excavation > 0. {
                let cut = Cut::new(leg, width);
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
    // Only the final southbound straight contains the release. Earlier
    // legs can cross its latitude while wrapping around a headland.
    let tail = route
        .iter()
        .rposition(|leg| !leg.straight_south())
        .map_or(0, |index| index + 1);
    let release = Leg {
        length: route[tail].start.point.y - release_y,
        ..route[tail]
    };
    for leg in route[..tail].iter().chain([&release]) {
        // Divide each complete leg evenly. A tiny remainder after a fixed
        // four-metre step would be rejected as a duplicate waypoint.
        let count = (leg.length / WAYPOINT_STEP).ceil();
        points.extend(stations(1., count, 1.).map(|i| leg.at(leg.length * (i / count)).point));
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
    mut guide: Option<Guide<'_>>,
) -> Option<DredgedChannel> {
    // Search on sparse soundings, then check every retained leg at metre
    // spacing. A missed obstruction blocks that transition on the next pass.
    let mut excluded = Vec::new();
    let (mut remaining, retries) = if guide.is_some() {
        (trace::MAX_EXPANSIONS, trace::MAX_RETRIES)
    } else {
        (MAX_EXPANSIONS, MAX_RETRIES)
    };
    let edge = survey.bounds[0].y;
    for attempt in 0..retries {
        // Reserve a final pass for inlets that need an immediate turn.
        // Fine soundings can also reject a transition on an otherwise
        // usable straight approach, so keep one retry with it enabled.
        if attempt + 1 == retries
            && let Some(g) = &mut guide
        {
            g.straight_start = false;
        }
        let straight = guide.as_ref().is_some_and(|g| g.straight_start);
        let reserve = if straight { remaining / 2 } else { 0 };
        remaining -= reserve;
        let route = search(
            survey,
            initial,
            dredge,
            &excluded,
            &mut remaining,
            guide.as_ref(),
        );
        remaining += reserve;
        let Some(route) = route else {
            if straight && let Some(g) = &mut guide {
                g.straight_start = false;
                continue;
            }
            return None;
        };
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
    guide: Option<&Guide<'_>>,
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

        for leg in next_legs(pose, here.bearing, edge, guide.is_some())
            .into_iter()
            .flatten()
        {
            // Leave the captain a full ship length after the stern clears
            // the walls. The three 14 m steps give 42 m of sailing room.
            if guide.is_some_and(|g| g.straight_start)
                && pose.point.distance(initial.point) < 34.
                && leg.bend().abs() > f32::EPSILON
            {
                continue;
            }
            let end = leg.end();
            if (guide.is_none() && (end.point.x - initial.point.x).abs() > LATERAL_REACH)
                || excluded.contains(&Transition::new(leg, initial, edge))
            {
                continue;
            }
            let terminal = end.point.y <= edge + 0.001;
            let goal = cell(end, initial.point);
            // The upcoming turn is unknown during sparse search. The final
            // survey adds and verifies both tapers once the route is fixed.
            let width = if leg.bend() == 0. {
                Width::Straight
            } else {
                Width::Wide
            };
            let Some(stage) = survey.survey_leg(leg, width, dredge && !terminal, SEARCH_STEP)
            else {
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
            let estimate = guide.map_or_else(
                || Cost {
                    excavation: cost.excavation,
                    travel: cost.travel + (end.point.y - edge).max(0.),
                },
                |guide| guide.estimate(end, cost, terminal),
            );
            pending.push(Pending {
                index: next,
                estimate,
            });
        }
    }
    None
}

fn next_legs(pose: Pose, bearing: i8, edge: f32, guided: bool) -> [Option<Leg>; 5] {
    let max_bearing = if guided {
        trace::MAX_BEARING
    } else {
        MAX_BEARING
    };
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
        (next.abs() <= max_bearing
            && leg.bend().abs() <= BEARING_STEP + 1e-6
            && leg.end().point.y - edge >= OPEN_REACH)
            .then_some(leg)
    });
    // An oblique berth axis need not coincide with the 15° heading grid.
    let along_axis = Leg {
        start: pose,
        end_bearing: pose.bearing,
        length: STEP_LENGTH,
    };
    let straight = (guided
        && (pose.bearing - f32::from(bearing) * BEARING_STEP).abs() > f32::EPSILON
        && along_axis.end().point.y - edge >= OPEN_REACH)
        .then_some(along_axis);
    [terminal, straight, steps[0], steps[1], steps[2]]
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
