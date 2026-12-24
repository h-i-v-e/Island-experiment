//! Bounded guidance for a survey traced from open sea back to a sheltered site.

use super::{Cost, Pose, STEP_LENGTH, Vec2, direction};

// Allow a slight return around a headland before turning south again.
pub(super) const MAX_BEARING: i8 = 7;
pub(super) const MAX_EXPANSIONS: usize = 320;
pub(super) const MAX_RETRIES: usize = 3;
const LOOKAHEAD: f32 = 2. * STEP_LENGTH;

pub(super) struct Guide<'a> {
    trace: &'a [Vec2],
    remaining: Vec<f32>,
    pub(super) straight_start: bool,
}

impl<'a> Guide<'a> {
    pub(super) fn new(trace: &'a [Vec2]) -> Option<Self> {
        let mut remaining = vec![0.; trace.len()];
        for (index, pair) in trace.windows(2).enumerate().rev() {
            remaining[index] = remaining[index + 1] + pair[0].distance(pair[1]);
        }
        let &length = remaining.first()?;
        (length.is_finite() && length > 0.).then_some(Self {
            trace,
            remaining,
            straight_start: true,
        })
    }

    // Rank by progress along the survey, not latitude. A two-step lookahead
    // encourages starting a turn before the coarse trace changes direction.
    // Excavation influences priority in metres of equivalent travel so a
    // shallow sill doesn't exhaust the budget searching all uncut water.
    pub(super) fn estimate(&self, pose: Pose, cost: Cost, terminal: bool) -> Cost {
        let mut travel = cost.travel + cost.excavation / 180.;
        if !terminal {
            let (distance, remaining) = self.project(pose.point);
            let aim = self.point_at((remaining - LOOKAHEAD).max(0.));
            let ahead = pose.point + direction(pose.bearing) * LOOKAHEAD;
            travel += 1.8 * remaining + 2. * distance + ahead.distance(aim);
        }
        Cost {
            excavation: 0.,
            travel,
        }
    }

    fn project(&self, point: Vec2) -> (f32, f32) {
        let mut nearest = f32::INFINITY;
        let mut remaining = 0.;
        for (i, pair) in self.trace.windows(2).enumerate() {
            let line = pair[1] - pair[0];
            let length_sq = line.length_squared();
            if length_sq == 0. {
                continue;
            }
            let t = ((point - pair[0]).dot(line) / length_sq).clamp(0., 1.);
            let distance_sq = point.distance_squared(pair[0] + line * t);
            if distance_sq < nearest {
                nearest = distance_sq;
                remaining = self.remaining[i] - t * (self.remaining[i] - self.remaining[i + 1]);
            }
        }
        (nearest.sqrt(), remaining)
    }

    fn point_at(&self, remaining: f32) -> Vec2 {
        let end = self.remaining.partition_point(|&r| r > remaining);
        if end == 0 {
            return self.trace[0];
        }
        let segment = self.remaining[end - 1] - self.remaining[end];
        let fraction = (self.remaining[end - 1] - remaining) / segment;
        self.trace[end - 1].lerp(self.trace[end], fraction)
    }
}
