//! Detached breakwater arms for piers on naturally navigable coasts.

use super::{
    HarbourFrame, LighthouseSite,
    footbridge::Footbridge,
    smoothstep,
    wall::{self, FOUNDATION_OUTSIDE, WallArm},
};
use crate::{
    Mesh, Vec2,
    piers::{DredgedChannel, PierLayout, Survey, TURN_RADIUS, quay},
    sea_mask::WaveShelter,
};

const BASIN_WALL_OFFSET: f32 = TURN_RADIUS + FOUNDATION_OUTSIDE + 10.;
const MOUTH_PAST_TURN: f32 = TURN_RADIUS + 14.;
const MOUTH_HALF_WIDTH: f32 = 25.;

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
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
        let mouth = turn + MOUTH_PAST_TURN;
        let berth_start =
            frame.local(layout.berth.position.truncate()).y - layout.berth.length * 0.5;
        let deck_edge = frame.local(layout.shore).x - layout.width * 0.5;
        let ship_edge = layout.berth.width * 0.5;
        let clearance = FOUNDATION_OUTSIDE + 2.0;
        // Keep both an axial approach and the straight-south natural exit
        // open. The latter may run diagonally through an angled harbour.
        let drift = Vec2::NEG_Y.dot(frame.across) / Vec2::NEG_Y.dot(frame.axis);
        let fit = |side: f32, inner_edge: f32| {
            let opening = |along: f32| (side * drift * (along - turn)).max(0.);
            // Follow the natural shore as far inland as possible. On an
            // uneven coast each arm can start at a different sounding.
            [28., 18., 8., 0., -8., -16.].into_iter().find_map(|lead| {
                // Allow the footbridge to meet the skewed end cap clear of the quay.
                let earliest = if side < 0. {
                    quay::FRONT + 3.
                } else {
                    quay::FRONT
                };
                let start = (berth_start - lead).max(earliest);
                let shoulder = (turn - TURN_RADIUS).max(start + 8.);
                let bend = turn + TURN_RADIUS;
                let nodes = [
                    Vec2::new(inner_edge + side * clearance, start),
                    Vec2::new(side * BASIN_WALL_OFFSET, shoulder),
                    Vec2::new(side * BASIN_WALL_OFFSET, turn),
                    Vec2::new(side * (BASIN_WALL_OFFSET + opening(bend)), bend),
                    Vec2::new(side * (MOUTH_HALF_WIDTH + opening(mouth)), mouth),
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
        self.footbridge().build(sample, &mut mesh)?;
        Some(mesh)
    }

    fn footbridge(&self) -> Footbridge {
        Footbridge::new(self.frame, self.arms[0].bridge_end(self.frame, self.sea))
    }

    pub(crate) fn lighthouse(&self) -> LighthouseSite {
        self.arms[0].lighthouse(self.frame, self.sea)
    }

    pub(crate) fn append_wall_navigation(&self, mesh: &mut Mesh) {
        self.footbridge().append_navigation(mesh);
        for arm in &self.arms {
            arm.append_navigation(self.frame, self.sea, mesh);
        }
    }

    pub(crate) fn clears_channel(&self, channel: &DredgedChannel) -> bool {
        // Release waypoints are at most four metres apart. Include two metres
        // of margin between samples around the 13 metre navigable ribbon.
        channel.release_waypoints().iter().all(|&point| {
            let local = self.frame.local(point);
            self.arms.iter().all(|arm| arm.clears_channel(local, 15.))
        })
    }

    pub(crate) fn wave_shelter(&self, point: Vec2) -> WaveShelter {
        let local = self.frame.local(point);
        let start = self.starts[0].max(self.starts[1]);
        wall::wave_shelter(
            &self.arms,
            local,
            self.mouth,
            smoothstep(start, start + 8., local.y),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::piers::find_coastal_pier;

    const BOUNDS: [Vec2; 2] = [Vec2::new(-100., -240.), Vec2::new(100., 80.)];

    #[test]
    fn shelters_the_berth_and_turning_basin_without_blocking_the_approach() {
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
        assert!(
            mesh.vertices
                .iter()
                .any(|vertex| { plan.frame.local(vertex.truncate()).y > turn + TURN_RADIUS })
        );
        for vertex in mesh.vertices {
            let point = plan.frame.local(vertex.truncate());
            assert!(point.distance(Vec2::new(0., turn)) > TURN_RADIUS);
            assert!(point.x < deck_x - half_deck || point.x > half_ship);
        }
        assert!(plan.wave_shelter(berth).suppression > 0.9);
        assert!(
            plan.wave_shelter(plan.frame.point(80., plan.mouth - 12.))
                .suppression
                < 0.01
        );
        assert!(
            plan.wave_shelter(layout.berth.approach.truncate())
                .suppression
                > 0.95
        );
        assert!(
            plan.wave_shelter(plan.frame.point(0., turn + TURN_RADIUS))
                .suppression
                > 0.95
        );
        assert!(
            plan.wave_shelter(plan.frame.point(0., plan.mouth + 14.))
                .suppression
                < 0.01
        );
    }

    #[test]
    fn the_detached_walk_shares_its_quay_and_wall_edges_for_either_berth_side() {
        let coast = |point: Vec2| Some((point.y * 0.14).max(-13.));
        let layout = find_coastal_pier(0., 0., BOUNDS, &coast, &|_| true, Some).unwrap();
        for sign in [1., -1.] {
            let mut layout = layout;
            layout.berth_side *= sign;
            let frame = HarbourFrame::new(layout.shore, layout.axis, layout.berth_side);
            for point in [&mut layout.berth.position, &mut layout.berth.approach] {
                *point = frame
                    .point(0., frame.local(point.truncate()).y)
                    .extend(point.z);
            }
            let plan = BreakwaterPlan::fit(&layout, BOUNDS, &coast).unwrap();
            let wall = plan.mesh(&coast).unwrap();
            let mut nav = crate::piers::build_pier_meshes(&layout, &coast)
                .unwrap()
                .navigation;
            plan.append_wall_navigation(&mut nav);
            super::super::tests::assert_landing(plan.lighthouse(), &wall, &nav);
            let bridge = plan.footbridge();
            for edge in [bridge.apron, bridge.landing] {
                let uses = nav
                    .triangles
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .filter(|tri| {
                        let vertices = tri.map(|i| nav.vertices[i as usize]);
                        edge.iter()
                            .all(|p| vertices.iter().any(|q| p.distance(*q) < 0.001))
                    })
                    .count();
                assert_eq!(uses, 2);
                for vertex in edge {
                    assert!(wall.vertices.contains(&vertex));
                    assert!((vertex.z - layout.deck_height).abs() < 0.001);
                }
            }
        }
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
