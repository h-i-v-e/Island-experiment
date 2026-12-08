//! The Explorer's shore-attached harbour, surveyed in island-local metres.

mod breakwater;
#[cfg(test)]
mod tests;
mod wall;

use super::{
    BERTH_LENGTH, BERTH_WIDTH, DECK_FREEBOARD, DECK_WIDTH, DEPTH_STEP, FENDER_GAP, MIN_DEPTH,
    PierBerth, PierLayout, Survey,
    channel::{DredgedChannel, plan_channel},
    coastal_eastings, find_coastal_pier, inside, stations,
};
use crate::{DecorationClearance, Mesh, Vec2};
pub(crate) use breakwater::BreakwaterPlan;
use wall::WallArm;

const BERTH_OFFSET: f32 = DECK_WIDTH * 0.5 + FENDER_GAP + BERTH_WIDTH * 0.5;
const DREDGED_DEPTH: f32 = 6.5;
// Triangle edges inside the excavation are refined to a maximum of two metres.
const BERTH_SUPPORT: f32 = 2.1;
const BERTH_SUPPORT_DEPTH: f32 = 6.25;
const BERTH_CUT_BLEND: f32 = 3.;
const BED_SIDE_BLEND: f32 = 7.;
const EXIT_BLEND: f32 = 16.;
const CHANNEL_HALF_WIDTH: f32 = 13.;
// The hull turns with the tender, which reaches 22.5 m ahead before orbiting.
const TURNING_RADIUS: f32 = 28.;
const TURN_PAST_DECK: f32 = TURNING_RADIUS + 4.;
const MOUTH_PAST_TURN: f32 = TURNING_RADIUS + 8.;
const MOUTH_WALL_OFFSET: f32 = CHANNEL_HALF_WIDTH + 6.5;
// Clear the masonry and leave the hull room to straighten before the first bend.
const CHANNEL_JOIN_PAST_MOUTH: f32 = 24.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct HarbourPlan {
    pub(crate) layout: PierLayout,
    frame: HarbourFrame,
    walls: [WallArm; 2],
    berth_start: f32,
    mouth: f32,
    exit: HarbourExit,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum HarbourExit {
    Straight { natural_water: f32 },
    Channel,
}

impl HarbourPlan {
    /// Return the natural bed outside the cut and keep deeper soundings intact.
    pub(crate) fn bed_height(&self, point: Vec2, existing: f32) -> f32 {
        let local = self.frame.local(point);
        let depth = self.sea() - DREDGED_DEPTH;
        let fade = self.exit_fade();
        if local.y <= 0.
            || local.y >= fade + EXIT_BLEND
            || existing <= depth
            || (self.exit == HarbourExit::Channel && existing >= self.sea())
        {
            return existing;
        }
        let from_shore = smoothstep(0., 3., local.y);
        let from_exit = 1. - smoothstep(fade, fade + EXIT_BLEND, local.y);
        // Follow the wet edge of irregular beaches between the two wall roots.
        let naturally_wet = 1. - smoothstep(self.sea() - 0.25, self.sea() + 0.25, existing);
        let below_shore = naturally_wet.max(self.berth_cut(local, existing));
        let [west, east] = self.bed_edges(local.y);
        let across = (local.x - west).min(east - local.x);
        let from_walls = smoothstep(-BED_SIDE_BLEND, 0., across);
        let blend = from_shore * from_exit * below_shore * from_walls;
        (depth - existing).mul_add(blend, existing)
    }

    /// Fraction of the incoming wave amplitude removed by the enclosing arms.
    pub(crate) fn wave_suppression(&self, point: Vec2) -> f32 {
        let local = self.frame.local(point);
        if local.y < -10. || local.y > self.mouth + 14. {
            return 0.;
        }
        let [west, east] = self.water_edges(local.y);
        let across = (local.x - west).min(east - local.x);
        let from_walls = smoothstep(-8., 1., across);
        let from_shore = smoothstep(-10., 3., local.y);
        let from_mouth = 1. - smoothstep(self.mouth - 12., self.mouth + 14., local.y);
        from_walls * from_shore * from_mouth
    }

    /// Inclusive metre-space AABB covering the cut and all of its tapers.
    pub(crate) fn excavation_bounds(&self) -> [Vec2; 2] {
        let [west, east] = self.walls.map(|wall| wall.widest_x());
        let across = [west + 6.5 - BED_SIDE_BLEND, east - 6.5 + BED_SIDE_BLEND];
        across
            .into_iter()
            .flat_map(|x| [0., self.exit_fade() + EXIT_BLEND].map(|y| self.frame.point(x, y)))
            .fold(
                [Vec2::splat(f32::INFINITY), Vec2::splat(f32::NEG_INFINITY)],
                |[min, max], point| [min.min(point), max.max(point)],
            )
    }

    /// A closed masonry surface in the same coordinates as the pier meshes.
    pub(crate) fn wall_mesh(&self, sample: &impl Fn(Vec2) -> Option<f32>) -> Option<Mesh> {
        let mut mesh = Mesh::default();
        for arm in &self.walls {
            arm.build(self.frame, self.sea(), sample, &mut mesh)?;
        }
        Some(mesh)
    }

    /// Footprint of each wall where it meets the beach and its decorations.
    pub(crate) fn wall_clearances(&self) -> [DecorationClearance; 2] {
        self.walls.map(|arm| arm.land_clearance(self.frame))
    }

    fn sea(&self) -> f32 {
        self.layout.berth.position.z
    }

    fn water_edges(&self, along: f32) -> [f32; 2] {
        [
            self.walls[0].easting_at(along) + 6.5,
            self.walls[1].easting_at(along) - 6.5,
        ]
    }

    fn bed_edges(&self, along: f32) -> [f32; 2] {
        let [west, east] = self.water_edges(along);
        if self.exit == HarbourExit::Channel {
            // Give the join a full-depth shoulder for the refined terrain triangles.
            let support = BERTH_SUPPORT * smoothstep(self.mouth + 4., self.mouth + 12., along);
            [west - support, east + support]
        } else {
            [west, east]
        }
    }

    fn channel_join(&self) -> f32 {
        self.mouth + CHANNEL_JOIN_PAST_MOUTH
    }

    fn exit_fade(&self) -> f32 {
        match self.exit {
            HarbourExit::Straight { natural_water } => natural_water,
            HarbourExit::Channel => self.channel_join() + BERTH_SUPPORT,
        }
    }

    fn berth_cut(&self, local: Vec2, existing: f32) -> f32 {
        let half_width = BERTH_WIDTH * 0.5 + BERTH_SUPPORT;
        let bow = self.berth_start - BERTH_SUPPORT;
        let stern = self.berth_start + BERTH_LENGTH + BERTH_SUPPORT;
        let clearance = (half_width - local.x.abs())
            .min(local.y - bow)
            .min(stern - local.y);
        // Shallow intertidal cells beside the berth need a plateau for the mesh
        // to interpolate a safe bed all the way to the published berth edge.
        let wet_approach = 1. - smoothstep(self.sea(), self.sea() + 0.3, existing);
        smoothstep(-BERTH_CUT_BLEND, 0., clearance) * wet_approach
    }

    /// Check the built berth, turning basin and straight mouth reach.
    pub(crate) fn certify(&self, sample: &(impl Fn(Vec2) -> Option<f32> + ?Sized)) -> bool {
        let turn = self.frame.local(self.layout.berth.approach.truncate()).y;
        let depth_at = |x, y| {
            sample(self.frame.point(x, y))
                .filter(|bed| bed.is_finite())
                .map(|bed| self.sea() - bed)
        };
        let exit = match self.exit {
            HarbourExit::Straight { natural_water } => natural_water + EXIT_BLEND,
            HarbourExit::Channel => self.channel_join(),
        };
        let berth_width = BERTH_WIDTH * 0.5 + BERTH_SUPPORT;
        let [bow, stern] = [
            self.berth_start - BERTH_SUPPORT,
            self.berth_start + BERTH_LENGTH + BERTH_SUPPORT,
        ];
        let support_survey = || {
            stations(bow, stern, 0.5).all(|y| {
                stations(-berth_width, berth_width, 0.5)
                    .all(|x| depth_at(x, y).is_some_and(|depth| depth >= BERTH_SUPPORT_DEPTH))
            })
        };
        let deep_row = |y, half_width: f32| {
            stations(-half_width, half_width, DEPTH_STEP)
                .all(|x| depth_at(x, y).is_some_and(|depth| depth >= MIN_DEPTH))
        };
        support_survey()
            && stations(self.berth_start, exit, DEPTH_STEP).all(|y| deep_row(y, CHANNEL_HALF_WIDTH))
            && stations(-TURNING_RADIUS, TURNING_RADIUS, DEPTH_STEP).all(|offset| {
                let width = (TURNING_RADIUS * TURNING_RADIUS - offset * offset).sqrt();
                deep_row(turn + offset, width)
            })
    }

    fn wet_envelope(&self, survey: &Survey<'_, impl Fn(Vec2) -> Option<f32>>) -> bool {
        self.excavation_bounds()
            .into_iter()
            .all(|point| inside(point, survey.bounds))
            && self.certify(&|point| {
                survey
                    .height(point)
                    .map(|height| self.bed_height(point, height))
            })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct HarbourFrame {
    origin: Vec2,
    axis: Vec2,
    across: Vec2,
}

impl HarbourFrame {
    fn new(shore: Vec2, axis: Vec2, side: f32) -> Self {
        let across = axis.perp() * side;
        Self {
            origin: shore + across * BERTH_OFFSET,
            axis,
            across,
        }
    }

    fn point(self, across: f32, along: f32) -> Vec2 {
        self.origin + self.vector(Vec2::new(across, along))
    }

    fn vector(self, local: Vec2) -> Vec2 {
        self.across * local.x + self.axis * local.y
    }

    fn local(self, point: Vec2) -> Vec2 {
        let offset = point - self.origin;
        Vec2::new(offset.dot(self.across), offset.dot(self.axis))
    }
}

/// Search the same ocean-facing shoreline as the other coastal pier planner.
#[cfg(test)]
pub(crate) fn find_coastal_harbour<T>(
    preferred_x: f32,
    sea_level: f32,
    bounds: [Vec2; 2],
    sample: &impl Fn(Vec2) -> Option<f32>,
    shoreline_allowed: &impl Fn(Vec2) -> bool,
    mut build: impl FnMut(HarbourPlan) -> Option<T>,
) -> Option<T> {
    let survey = Survey {
        sea_level,
        bounds,
        sample,
    };
    find_harbour(
        preferred_x,
        &survey,
        shoreline_allowed,
        None::<&fn(Vec2) -> bool>,
        |plan, _| build(plan),
    )
}

/// Check the straight harbour first and survey an outside route if the berth
/// and mouth fit but the usual offshore approach is obstructed.
pub(crate) fn find_coastal_harbour_with_works<T>(
    preferred_x: f32,
    sea_level: f32,
    bounds: [Vec2; 2],
    sample: &impl Fn(Vec2) -> Option<f32>,
    shoreline_allowed: &impl Fn(Vec2) -> bool,
    cut_allowed: &impl Fn(Vec2) -> bool,
    build: impl FnMut(HarbourPlan, Option<DredgedChannel>) -> Option<T>,
) -> Option<T> {
    let survey = Survey {
        sea_level,
        bounds,
        sample,
    };
    find_harbour(
        preferred_x,
        &survey,
        shoreline_allowed,
        Some(cut_allowed),
        build,
    )
}

fn find_harbour<T>(
    preferred_x: f32,
    survey: &Survey<'_, impl Fn(Vec2) -> Option<f32>>,
    shoreline_allowed: &impl Fn(Vec2) -> bool,
    cut_allowed: Option<&impl Fn(Vec2) -> bool>,
    mut build: impl FnMut(HarbourPlan, Option<DredgedChannel>) -> Option<T>,
) -> Option<T> {
    let [min, max] = survey.bounds;
    if !preferred_x.is_finite()
        || !survey.sea_level.is_finite()
        || !min.is_finite()
        || !max.is_finite()
        || !min.cmplt(max).all()
    {
        return None;
    }
    let mut fit = |shore| fit_harbour(survey, shore, shoreline_allowed, cut_allowed, &mut build);
    // The straight pier survey can relocate to clear its approach. Try the
    // preferred shore first when we can survey an outside route from it.
    let preferred_shore = cut_allowed
        .and_then(|_| survey.shore(preferred_x, min.y, max.y))
        .filter(|shore| shoreline_allowed(*shore));
    if let Some(result) = preferred_shore.and_then(&mut fit) {
        return Some(result);
    }

    let next_shore_allowed = |shore| Some(shore) != preferred_shore && shoreline_allowed(shore);
    if let Some(pier) = find_coastal_pier(
        preferred_x,
        survey.sea_level,
        survey.bounds,
        survey.sample,
        shoreline_allowed,
        Some,
    ) {
        return fit_near_landfall(survey, pier.shore, &next_shore_allowed, fit);
    }
    survey
        .coastal_shores(preferred_x)
        .filter(|shore| next_shore_allowed(*shore))
        .find_map(fit)
}

fn fit_near_landfall<T>(
    survey: &Survey<'_, impl Fn(Vec2) -> Option<f32>>,
    landfall: Vec2,
    shoreline_allowed: &impl Fn(Vec2) -> bool,
    mut fit: impl FnMut(Vec2) -> Option<T>,
) -> Option<T> {
    let [min, max] = survey.bounds;
    let mut eastings = coastal_eastings(landfall.x, survey.bounds)
        .into_iter()
        .peekable();
    let mut pending = Vec::new();
    for radius in [80., 160., 320., 640., f32::INFINITY] {
        // Any shore closer than this radius in 2D must also be within it in X.
        while let Some(x) = eastings.next_if(|x| (x - landfall.x).abs() <= radius) {
            if let Some(shore) = survey.shore(x, min.y, max.y)
                && shoreline_allowed(shore)
            {
                pending.push(shore);
            }
        }
        pending.sort_unstable_by(|a, b| {
            b.distance_squared(landfall)
                .total_cmp(&a.distance_squared(landfall))
                .then_with(|| b.x.total_cmp(&a.x))
        });
        while let Some(&shore) = pending
            .last()
            .filter(|p| p.distance_squared(landfall) <= radius * radius)
        {
            pending.pop();
            if let Some(result) = fit(shore) {
                return Some(result);
            }
        }
    }
    None
}

fn fit_harbour<T>(
    survey: &Survey<'_, impl Fn(Vec2) -> Option<f32>>,
    shore: Vec2,
    shoreline_allowed: &impl Fn(Vec2) -> bool,
    cut_allowed: Option<&impl Fn(Vec2) -> bool>,
    build: &mut impl FnMut(HarbourPlan, Option<DredgedChannel>) -> Option<T>,
) -> Option<T> {
    let mut alternatives = Vec::new();
    let mut straight_fit = false;
    for angle in [0_f32, 12., -12., 24., -24.] {
        let (sin, cos) = angle.to_radians().sin_cos();
        let axis = Vec2::new(sin, -cos);
        let Some(landing) = survey.landing(shore, axis, shoreline_allowed) else {
            continue;
        };
        for berth_start in [6., 10., 14.] {
            // Two metres of deck beyond the 34 metre hull's stern at rest.
            let pier_length = berth_start + BERTH_LENGTH - 2.;
            if survey.unobstructed_deck(shore, axis, pier_length) != Some(pier_length) {
                continue;
            }
            for side in [1., -1.] {
                let frame = HarbourFrame::new(shore, axis, side);
                let turn = pier_length + TURN_PAST_DECK;
                let mouth = turn + MOUTH_PAST_TURN;
                let layout = PierLayout {
                    shore,
                    start: landing,
                    end: shore + axis * pier_length,
                    axis,
                    deck_height: survey.sea_level + DECK_FREEBOARD,
                    width: DECK_WIDTH,
                    berth_side: side,
                    berth: PierBerth {
                        position: frame
                            .point(0., berth_start + BERTH_LENGTH * 0.5)
                            .extend(survey.sea_level),
                        approach: frame.point(0., turn).extend(survey.sea_level),
                        heading: -axis,
                        min_depth: MIN_DEPTH,
                        length: BERTH_LENGTH,
                        width: BERTH_WIDTH,
                    },
                };
                let Some(basin) =
                    fit_basin(survey, layout, frame, mouth, berth_start, shoreline_allowed)
                else {
                    continue;
                };
                if let Some(natural_water) = find_natural_water(survey, frame, mouth) {
                    let plan = HarbourPlan {
                        exit: HarbourExit::Straight { natural_water },
                        ..basin
                    };
                    if plan.wet_envelope(survey) {
                        straight_fit = true;
                        if let Some(result) = build(plan, None) {
                            return Some(result);
                        }
                    }
                }
                if cut_allowed.is_some() && !straight_fit {
                    alternatives.push(basin);
                }
            }
        }
    }
    let cut_allowed = cut_allowed.filter(|_| !straight_fit)?;
    alternatives.into_iter().find_map(|plan| {
        fit_outside_channel(survey, &plan, cut_allowed)
            .and_then(|channel| build(plan, Some(channel)))
    })
}

fn fit_basin(
    survey: &Survey<'_, impl Fn(Vec2) -> Option<f32>>,
    layout: PierLayout,
    frame: HarbourFrame,
    mouth: f32,
    berth_start: f32,
    shoreline_allowed: &impl Fn(Vec2) -> bool,
) -> Option<HarbourPlan> {
    let walls = [
        WallArm::fit(
            survey,
            frame,
            [-39., -42., -43., -34., -MOUTH_WALL_OFFSET],
            [37., mouth - 30., mouth - 10., mouth],
            shoreline_allowed,
        )?,
        WallArm::fit(
            survey,
            frame,
            [44., 47., 47., 36., MOUTH_WALL_OFFSET],
            [34., mouth - 34., mouth - 12., mouth - 1.5],
            shoreline_allowed,
        )?,
    ];
    Some(HarbourPlan {
        layout,
        frame,
        walls,
        berth_start,
        mouth,
        exit: HarbourExit::Channel,
    })
}

fn fit_outside_channel(
    survey: &Survey<'_, impl Fn(Vec2) -> Option<f32>>,
    plan: &HarbourPlan,
    cut_allowed: &impl Fn(Vec2) -> bool,
) -> Option<DredgedChannel> {
    if !plan.wet_envelope(survey) || !basin_cut_allowed(survey, plan, cut_allowed) {
        return None;
    }
    let staged_bed = |point| {
        survey
            .height(point)
            .map(|height| plan.bed_height(point, height))
    };
    plan_channel(
        plan.frame.point(0., plan.channel_join()),
        plan.layout.axis,
        survey.sea_level,
        survey.bounds,
        &staged_bed,
        cut_allowed,
    )
}

fn basin_cut_allowed(
    survey: &Survey<'_, impl Fn(Vec2) -> Option<f32>>,
    plan: &HarbourPlan,
    cut_allowed: &impl Fn(Vec2) -> bool,
) -> bool {
    stations(0., plan.exit_fade() + EXIT_BLEND, DEPTH_STEP).all(|along| {
        let [west, east] = plan.bed_edges(along);
        stations(west - BED_SIDE_BLEND, east + BED_SIDE_BLEND, DEPTH_STEP).all(|across| {
            let point = plan.frame.point(across, along);
            cut_allowed(point)
                || survey
                    .height(point)
                    .is_some_and(|height| plan.bed_height(point, height) >= height)
        })
    })
}

fn find_natural_water(
    survey: &Survey<'_, impl Fn(Vec2) -> Option<f32>>,
    frame: HarbourFrame,
    mouth: f32,
) -> Option<f32> {
    stations(mouth + 8., mouth + 108., 2.).find(|&start| {
        let exit = start + EXIT_BLEND;
        let gentle_join = stations(start, exit + 4., DEPTH_STEP).all(|y| {
            survey
                .deep_row(frame.point(0., y), frame.across, CHANNEL_HALF_WIDTH + 2.)
                .is_some()
        });
        if !gentle_join {
            return false;
        }
        // From the graded exit, verify open sea on the ocean side of the tile.
        let point = frame.point(0., exit);
        stations(survey.bounds[0].y, point.y, DEPTH_STEP).all(|y| {
            survey
                .deep_row(Vec2::new(point.x, y), Vec2::X, CHANNEL_HALF_WIDTH)
                .is_some()
        })
    })
}

fn smoothstep(low: f32, high: f32, value: f32) -> f32 {
    let amount = ((value - low) / (high - low)).clamp(0., 1.);
    amount * amount * (3. - 2. * amount)
}
