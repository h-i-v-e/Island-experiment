//! Survey wet berths and unfinished exits before laying out town roads.

use super::{
    BERTH_LENGTH, BERTH_WIDTH, BreakwaterPlan, DECK_FREEBOARD, DECK_WIDTH, DEPTH_STEP,
    DredgedChannel, FENDER_GAP, PierBerth, PierLayout, Survey, TURN_RADIUS, channel::plan_channel,
    seaward_axes, stations, survey_pier_landings,
};
use crate::Vec2;

const BED_DEPTH: f32 = 6.5;
const BANK_BLEND: f32 = 7.;
const CUT_MARGIN: f32 = 30.;
const WORK_SURVEYS: usize = 24;
const LANDING_SPACING: f32 = 10.;

#[derive(Clone, Copy, Debug)]
pub(crate) struct PierBasin {
    layout: PierLayout,
}

impl PierBasin {
    pub(crate) fn excavation_bounds(self) -> [Vec2; 2] {
        let turn = self.layout.berth.approach.truncate();
        let bow = self.layout.berth.position.truncate() - self.layout.axis * (BERTH_LENGTH * 0.5);
        [
            (turn - TURN_RADIUS).min(bow - BERTH_WIDTH * 0.5) - BANK_BLEND,
            (turn + TURN_RADIUS).max(bow + BERTH_WIDTH * 0.5) + BANK_BLEND,
        ]
    }

    pub(crate) fn bed_height(self, point: Vec2, existing: f32) -> f32 {
        let sea = self.layout.berth.position.z;
        let floor = sea - BED_DEPTH;
        if existing >= sea || existing <= floor {
            return existing;
        }
        let centre = self.layout.berth.position.truncate();
        let turn = self.layout.berth.approach.truncate();
        let offset = point - centre;
        let axis = self.layout.axis;
        let along = offset.dot(axis);
        let berth_and_lane = (BERTH_WIDTH * 0.5 - offset.dot(axis.perp()).abs())
            .min(along + BERTH_LENGTH * 0.5)
            .min((turn - centre).dot(axis) - along);
        let basin = TURN_RADIUS - point.distance(turn);
        let weight = ((berth_and_lane.max(basin) + BANK_BLEND) / BANK_BLEND).clamp(0., 1.);
        existing + (floor - existing) * weight * weight * (3. - 2. * weight)
    }
}

pub(crate) struct PierWorks {
    pub(crate) channel: DredgedChannel,
    pub(crate) basin: Option<PierBasin>,
}

impl PierWorks {
    pub(crate) fn survey(
        layout: PierLayout,
        bounds: [Vec2; 2],
        sample: &impl Fn(Vec2) -> Option<f32>,
        allowed: &impl Fn(Vec2) -> bool,
    ) -> Option<Self> {
        let sea = layout.berth.position.z;
        let basin = (!certify_berth(layout, bounds, sample, false)).then_some(PierBasin { layout });
        if let Some(basin) = basin {
            let [min, max] = basin.excavation_bounds();
            if !(min.cmpge(bounds[0] + CUT_MARGIN).all() && max.cmple(bounds[1] - CUT_MARGIN).all())
            {
                return None;
            }
        }
        let staged = |point| {
            let height = sample(point)?;
            Some(match basin {
                Some(basin) if allowed(point) => basin.bed_height(point, height),
                _ => height,
            })
        };
        if !certify_berth(layout, bounds, &staged, false) {
            return None;
        }
        let breakwater = BreakwaterPlan::fit(&layout, bounds, &staged)?;
        let channel = plan_channel(
            layout.berth.approach.truncate(),
            layout.axis,
            sea,
            bounds,
            &staged,
            allowed,
        )?;
        breakwater
            .clears_channel(&channel)
            .then_some(Self { channel, basin })
    }
}

pub(crate) fn certify_berth(
    layout: PierLayout,
    bounds: [Vec2; 2],
    sample: &impl Fn(Vec2) -> Option<f32>,
    straight_exit: bool,
) -> bool {
    let survey = Survey {
        sea_level: layout.berth.position.z,
        bounds,
        sample,
    };
    let axis = layout.axis;
    let centre = layout.berth.position.truncate();
    let turn = layout.berth.approach.truncate();
    let half_length = BERTH_LENGTH * 0.5;
    let berth_end = centre + axis * half_length;
    let local_clear = stations(-half_length, half_length, DEPTH_STEP).all(|along| {
        survey
            .deep_row(centre + axis * along, axis.perp(), BERTH_WIDTH * 0.5)
            .is_some()
    });
    local_clear
        && if straight_exit {
            survey.clear_approach(berth_end, turn, axis)
        } else {
            survey.clear_basin(berth_end, turn, axis)
        }
}

pub(crate) fn survey_piers_with_works(
    capital: Vec2,
    bounds: [Vec2; 2],
    sample: &impl Fn(Vec2) -> Option<f32>,
    landing_allowed: &impl Fn(Vec2) -> bool,
    cut_allowed: &impl Fn(Vec2) -> bool,
    site_clear: &impl Fn(PierLayout) -> bool,
    limit: usize,
) -> Vec<PierLayout> {
    let mut work_surveys = WORK_SURVEYS;
    let mut last_work_shore: Option<Vec2> = None;
    survey_pier_landings(
        capital,
        0.,
        bounds,
        sample,
        landing_allowed,
        limit,
        |survey, shore| {
            let natural = survey
                .fit_site(shore, landing_allowed)
                .filter(|layout| BreakwaterPlan::fit(layout, bounds, sample).is_some());
            natural
                .or_else(|| {
                    try_work_site(
                        survey,
                        shore,
                        landing_allowed,
                        cut_allowed,
                        &mut work_surveys,
                        &mut last_work_shore,
                    )
                    .map(|(layout, _)| layout)
                })
                .filter(|layout| site_clear(*layout))
        },
    )
}

pub(crate) fn find_coastal_work_pier(
    preferred_x: f32,
    sea: f32,
    bounds: [Vec2; 2],
    sample: &impl Fn(Vec2) -> Option<f32>,
    landing_allowed: &impl Fn(Vec2) -> bool,
    cut_allowed: &impl Fn(Vec2) -> bool,
    mut accept: impl FnMut(PierLayout, Option<PierWorks>) -> bool,
) {
    let survey = Survey {
        sea_level: sea,
        bounds,
        sample,
    };
    let mut work_surveys = WORK_SURVEYS;
    let mut last_work_shore: Option<Vec2> = None;
    for shore in survey
        .coastal_shores(preferred_x)
        .filter(|&point| landing_allowed(point))
    {
        if let Some(layout) = survey.fit_site(shore, landing_allowed)
            && BreakwaterPlan::fit(&layout, bounds, sample).is_some()
        {
            if accept(layout, None) {
                return;
            }
        } else if let Some((layout, works)) = try_work_site(
            &survey,
            shore,
            landing_allowed,
            cut_allowed,
            &mut work_surveys,
            &mut last_work_shore,
        ) && accept(layout, Some(works))
        {
            return;
        }
    }
}

fn try_work_site(
    survey: &Survey<'_, impl Fn(Vec2) -> Option<f32>>,
    shore: Vec2,
    landing_allowed: &impl Fn(Vec2) -> bool,
    cut_allowed: &impl Fn(Vec2) -> bool,
    work_surveys: &mut usize,
    last_work_shore: &mut Option<Vec2>,
) -> Option<(PierLayout, PierWorks)> {
    if *work_surveys == 0 || last_work_shore.is_some_and(|p| p.distance(shore) < LANDING_SPACING) {
        return None;
    }
    // Use the existing berth and basin if they fit. A shorter deck can also
    // work when a repair has to deepen both the basin and the exit.
    let existing = survey.fit_site_with(shore, landing_allowed, false);
    let shorter = seaward_axes()
        .into_iter()
        .take(3)
        .filter_map(|axis| {
            let start = survey.landing(shore, axis, landing_allowed)?;
            let berth_start = 10.;
            let deck_length = berth_start + BERTH_LENGTH;
            survey.unobstructed_deck(shore, axis, deck_length).map(|_| {
                [1., -1.]
                    .map(|side| short_pier(survey.sea_level, shore, start, axis, side, berth_start))
            })
        })
        .flatten();
    let local_budget = (*work_surveys).min(3);
    let mut layout_found = false;
    for layout in existing.into_iter().chain(shorter).take(local_budget) {
        if BreakwaterPlan::fit(&layout, survey.bounds, survey.sample).is_none() {
            continue;
        }
        layout_found = true;
        *work_surveys -= 1;
        if let Some(works) = PierWorks::survey(layout, survey.bounds, survey.sample, cut_allowed) {
            *last_work_shore = Some(shore);
            return Some((layout, works));
        }
    }
    if layout_found {
        *last_work_shore = Some(shore);
    }
    None
}

fn short_pier(
    sea: f32,
    shore: Vec2,
    start: crate::Vec3,
    axis: Vec2,
    side: f32,
    berth_start: f32,
) -> PierLayout {
    let length = berth_start + BERTH_LENGTH;
    let offset = axis.perp() * (side * (DECK_WIDTH * 0.5 + FENDER_GAP + BERTH_WIDTH * 0.5));
    let water_origin = shore + offset;
    PierLayout {
        shore,
        start,
        end: shore + axis * length,
        axis,
        deck_height: sea + DECK_FREEBOARD,
        width: DECK_WIDTH,
        berth_side: side,
        berth: PierBerth {
            position: (water_origin + axis * (berth_start + BERTH_LENGTH * 0.5)).extend(sea),
            approach: (water_origin + axis * (length + TURN_RADIUS + 3.)).extend(sea),
            heading: -axis,
            min_depth: super::MIN_DEPTH,
            length: BERTH_LENGTH,
            width: BERTH_WIDTH,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOUNDS: [Vec2; 2] = [Vec2::new(-160., -380.), Vec2::new(160., 100.)];

    fn barred_coast(point: Vec2) -> Option<f32> {
        let coast = (point.y * 0.13).max(-12.);
        Some(if (-280. ..-265.).contains(&point.y) {
            -3.
        } else {
            coast
        })
    }

    #[test]
    fn the_town_survey_reserves_a_landing_behind_a_dredgeable_bar() {
        let capital = Vec2::new(0., 8.);
        assert!(crate::piers::plan_pier(capital, 0., BOUNDS, &barred_coast, &|_| true).is_none());
        let layouts = survey_piers_with_works(
            capital,
            BOUNDS,
            &barred_coast,
            &|_| true,
            &|_| true,
            &|_| true,
            1,
        );
        let layout = layouts
            .first()
            .expect("an attainable landhead survives the survey");
        assert!(layout.shore.x.abs() < 1.);
        let works = PierWorks::survey(*layout, BOUNDS, &barred_coast, &|_| true).unwrap();
        assert!(works.channel.excavation_cost() > 0.);
        assert_eq!(
            works.channel.release_waypoints().first(),
            Some(&layout.berth.approach.truncate())
        );
    }

    #[test]
    fn protected_shoal_leaves_no_harbour_shortlist_entry() {
        let protect_bar = |point: Vec2| !(-286. ..-259.).contains(&point.y);
        assert!(
            survey_piers_with_works(
                Vec2::new(0., 8.),
                BOUNDS,
                &barred_coast,
                &|_| true,
                &protect_bar,
                &|_| true,
                1,
            )
            .is_empty()
        );
    }
}
