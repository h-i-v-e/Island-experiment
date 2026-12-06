//! The Explorer's shore-attached harbour, surveyed in island-local metres.

mod breakwater;
#[cfg(test)]
mod tests;
mod wall;

use super::{
    BERTH_LENGTH, BERTH_WIDTH, DECK_FREEBOARD, DECK_WIDTH, DEPTH_STEP, FENDER_GAP, MIN_DEPTH,
    PierBerth, PierLayout, Survey, coastal_eastings, find_coastal_pier, inside, stations,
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct HarbourPlan {
    pub(crate) layout: PierLayout,
    frame: HarbourFrame,
    walls: [WallArm; 2],
    berth_start: f32,
    mouth: f32,
    natural_water: f32,
}

impl HarbourPlan {
    /// Return the natural bed outside the cut and keep deeper soundings intact.
    pub(crate) fn bed_height(&self, point: Vec2, existing: f32) -> f32 {
        let local = self.frame.local(point);
        let depth = self.sea() - DREDGED_DEPTH;
        if local.y <= 0. || local.y >= self.natural_water + EXIT_BLEND || existing <= depth {
            return existing;
        }
        let from_shore = smoothstep(0., 3., local.y);
        let from_exit =
            1. - smoothstep(self.natural_water, self.natural_water + EXIT_BLEND, local.y);
        // Follow the wet edge of irregular beaches between the two wall roots.
        let naturally_wet = 1. - smoothstep(self.sea() - 0.25, self.sea() + 0.25, existing);
        let below_shore = naturally_wet.max(self.berth_cut(local, existing));
        let [west, east] = self.water_edges(local.y);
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
            .flat_map(|x| [0., self.natural_water + EXIT_BLEND].map(|y| self.frame.point(x, y)))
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

    fn wet_envelope(&self, survey: &Survey<'_, impl Fn(Vec2) -> Option<f32>>) -> bool {
        let turn = self.frame.local(self.layout.berth.approach.truncate()).y;
        let depth_at = |x, y| {
            let point = self.frame.point(x, y);
            survey
                .height(point)
                .map(|height| self.sea() - self.bed_height(point, height))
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
            && stations(
                self.berth_start,
                self.natural_water + EXIT_BLEND,
                DEPTH_STEP,
            )
            .all(|y| deep_row(y, CHANNEL_HALF_WIDTH))
            && stations(-TURNING_RADIUS, TURNING_RADIUS, DEPTH_STEP).all(|offset| {
                let width = (TURNING_RADIUS * TURNING_RADIUS - offset * offset).sqrt();
                deep_row(turn + offset, width)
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
/// The caller may reject a site whose required ground or meshes cannot be installed.
pub(crate) fn find_coastal_harbour<T>(
    preferred_x: f32,
    sea_level: f32,
    bounds: [Vec2; 2],
    sample: &impl Fn(Vec2) -> Option<f32>,
    shoreline_allowed: &impl Fn(Vec2) -> bool,
    mut build: impl FnMut(HarbourPlan) -> Option<T>,
) -> Option<T> {
    let [min, max] = bounds;
    if !preferred_x.is_finite()
        || !sea_level.is_finite()
        || !min.is_finite()
        || !max.is_finite()
        || !min.cmplt(max).all()
    {
        return None;
    }
    let survey = Survey {
        sea_level,
        bounds,
        sample,
    };
    if let Some(pier) = find_coastal_pier(
        preferred_x,
        sea_level,
        bounds,
        sample,
        shoreline_allowed,
        Some,
    ) {
        return fit_near_landfall(&survey, pier.shore, shoreline_allowed, &mut build);
    }
    for shore in survey
        .coastal_shores(preferred_x)
        .filter(|p| shoreline_allowed(*p))
    {
        if let Some(result) = fit_harbour(&survey, shore, shoreline_allowed, &mut build) {
            return Some(result);
        }
    }
    None
}

fn fit_near_landfall<T>(
    survey: &Survey<'_, impl Fn(Vec2) -> Option<f32>>,
    landfall: Vec2,
    shoreline_allowed: &impl Fn(Vec2) -> bool,
    build: &mut impl FnMut(HarbourPlan) -> Option<T>,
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
            if let Some(result) = fit_harbour(survey, shore, shoreline_allowed, build) {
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
    build: &mut impl FnMut(HarbourPlan) -> Option<T>,
) -> Option<T> {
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
                if let Some(plan) =
                    fit_basin(survey, layout, frame, mouth, berth_start, shoreline_allowed)
                    && let Some(result) = build(plan)
                {
                    return Some(result);
                }
            }
        }
    }
    None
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
    let natural_water = find_natural_water(survey, frame, mouth)?;
    let plan = HarbourPlan {
        layout,
        frame,
        walls,
        berth_start,
        mouth,
        natural_water,
    };
    (plan
        .excavation_bounds()
        .into_iter()
        .all(|p| inside(p, survey.bounds))
        && plan.wet_envelope(survey))
    .then_some(plan)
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
