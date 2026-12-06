//! Detached breakwater arms for piers on naturally navigable coasts.

use super::{
    HarbourFrame, smoothstep,
    wall::{FOUNDATION_OUTSIDE, WallArm},
};
use crate::{
    Mesh, Vec2,
    piers::{PierLayout, Survey, TURN_RADIUS},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BreakwaterPlan {
    frame: HarbourFrame,
    arms: [WallArm; 2],
    starts: [f32; 2],
    sea: f32,
    mouth: f32,
}

impl BreakwaterPlan {
    pub(crate) fn fit(
        layout: &PierLayout,
        bounds: [Vec2; 2],
        sample: &impl Fn(Vec2) -> Option<f32>,
    ) -> Option<Self> {
        let frame = HarbourFrame::new(layout.shore, layout.axis, layout.berth_side);
        let sea = layout.berth.position.z;
        let survey = Survey {
            sea_level: sea,
            bounds,
            sample,
        };
        let turn = frame.local(layout.berth.approach.truncate()).y;
        let mouth = turn - TURN_RADIUS - FOUNDATION_OUTSIDE - 0.5;
        let berth_start =
            frame.local(layout.berth.position.truncate()).y - layout.berth.length * 0.5;
        let deck_edge = frame.local(layout.shore).x - layout.width * 0.5;
        let ship_edge = layout.berth.width * 0.5;
        let clearance = FOUNDATION_OUTSIDE + 2.0;
        let fit = |side: f32, inner_edge: f32| {
            let inside = inner_edge + side * clearance;
            let outside = inside + side * 5.;
            // Follow the natural shore as far inland as possible. On an
            // uneven coast each arm can start at a different sounding.
            [28., 18., 8., 0., -8., -16.].into_iter().find_map(|lead| {
                let start = (berth_start - lead).max(2.);
                let span = mouth - start;
                if span < 21. {
                    return None;
                }
                let nodes = [
                    Vec2::new(inside, start),
                    Vec2::new(outside, start + span * 0.25),
                    Vec2::new(outside, mouth - 12.),
                    Vec2::new(inside + side * 2., mouth - 4.),
                    Vec2::new(inside, mouth),
                ];
                let arm = WallArm::offshore(&survey, frame, nodes)?;
                Some((arm, start))
            })
        };
        let (west, west_start) = fit(-1., deck_edge)?;
        let (east, east_start) = fit(1., ship_edge)?;
        Some(Self {
            frame,
            arms: [west, east],
            starts: [west_start, east_start],
            sea,
            mouth,
        })
    }

    pub(crate) fn mesh(&self, sample: &impl Fn(Vec2) -> Option<f32>) -> Option<Mesh> {
        let mut mesh = Mesh::default();
        for arm in &self.arms {
            arm.build(self.frame, self.sea, sample, &mut mesh)?;
        }
        Some(mesh)
    }

    pub(crate) fn wave_suppression(&self, point: Vec2) -> f32 {
        let local = self.frame.local(point);
        let start = self.starts[0].max(self.starts[1]);
        if local.y < start || local.y > self.mouth + 6. {
            return 0.;
        }
        let [west, east] = self.arms.map(|arm| arm.easting_at(local.y));
        let inside = (local.x - west).min(east - local.x) - FOUNDATION_OUTSIDE;
        smoothstep(-2., 3., inside)
            * smoothstep(start, start + 10., local.y)
            * (1. - smoothstep(self.mouth - 7., self.mouth + 6., local.y))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::piers::find_coastal_pier;

    const BOUNDS: [Vec2; 2] = [Vec2::new(-100., -240.), Vec2::new(100., 80.)];

    #[test]
    fn protects_the_berth_beside_the_deck_and_leaves_the_turn_clear() {
        let coast = |point: Vec2| Some((point.y * 0.14).max(-13.));
        let layout = find_coastal_pier(0., 0., BOUNDS, &coast, &|_| true, Some).unwrap();
        let plan = BreakwaterPlan::fit(&layout, BOUNDS, &coast).unwrap();
        let mesh = plan.mesh(&coast).unwrap();
        let berth = layout.berth.position.truncate();
        let half_ship = layout.berth.width * 0.5;
        let half_deck = layout.width * 0.5;
        let deck_x = plan.frame.local(layout.shore).x;
        let turn = plan.frame.local(layout.berth.approach.truncate()).y;

        assert!(!mesh.triangles.is_empty());
        assert!(mesh.vertices.iter().any(|p| p.z > 0.));
        for vertex in mesh.vertices {
            let point = plan.frame.local(vertex.truncate());
            assert!(point.y < turn - TURN_RADIUS);
            assert!(point.x < deck_x - half_deck || point.x > half_ship);
        }
        assert!(plan.wave_suppression(berth) > 0.9);
        assert!(plan.wave_suppression(plan.frame.point(40., plan.mouth - 12.)) < 0.01);
        assert!(plan.wave_suppression(layout.berth.approach.truncate()) < 0.01);
    }

    #[test]
    fn starts_offshore_of_an_irregular_shore() {
        let coast = |point: Vec2| {
            let shore = if point.x > 20. { -45. } else { 0. };
            Some(((point.y - shore) * 0.14).max(-13.))
        };
        let layout = find_coastal_pier(0., 0., BOUNDS, &coast, &|_| true, Some).unwrap();
        let plan = BreakwaterPlan::fit(&layout, BOUNDS, &coast).unwrap();
        assert!(plan.starts.iter().any(|start| *start > 45.));
        assert!(plan.mesh(&coast).is_some());
    }
}
