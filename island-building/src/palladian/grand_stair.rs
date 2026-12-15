//! An open imperial stair. Each storey has one double flight out and two single flights back.
mod arcade;

use self::arcade::LandingArcade;
use super::geometry::revolved_profile;
use crate::{
    MaterialSlot, StaircaseLayout, collision::BoxCollider, geometry::Builder,
    stairs::GRAND_FLIGHT_GAP,
};

const MARBLE: MaterialSlot = MaterialSlot::Marble;
const POST_HALF: f32 = 0.14;
const RAIL_TOP: f32 = 0.95;

pub(crate) struct GrandStair {
    steps: Vec<BoxCollider>,
    flights: Vec<Flight>,
    landing_count: usize,
    rails: Vec<Span>,
    arcades: Vec<LandingArcade>,
    posts: Vec<[f32; 3]>,
}

/// A straight run measured between two centre-line points, in building coordinates.
#[derive(Clone, Copy)]
struct Span {
    start: [f32; 3],
    end: [f32; 3],
    width: f32,
}

impl Span {
    fn length(self) -> f32 {
        (self.end[0] - self.start[0]).hypot(self.end[1] - self.start[1])
    }

    fn at(self, t: f32) -> [f32; 3] {
        std::array::from_fn(|i| self.start[i] + t * (self.end[i] - self.start[i]))
    }

    fn beam(self, builder: &mut Builder, width: f32, bottom: f32, top: f32) {
        let scale = width * 0.5 / self.length();
        let dx = (self.end[1] - self.start[1]) * scale;
        let dy = (self.start[0] - self.end[0]) * scale;
        let ring = |z| {
            let [start_x, start_y, start_z] = self.start;
            let [end_x, end_y, end_z] = self.end;
            [
                [start_x + dx, start_y + dy, start_z + z],
                [end_x + dx, end_y + dy, end_z + z],
                [end_x - dx, end_y - dy, end_z + z],
                [start_x - dx, start_y - dy, start_z + z],
            ]
        };
        let low = ring(bottom);
        let high = ring(top);
        builder.face(MARBLE, high);
        builder.face(MARBLE, [low[3], low[2], low[1], low[0]]);
        for i in 0..4 {
            let j = (i + 1) % 4;
            builder.face(MARBLE, [low[i], low[j], high[j], high[i]]);
        }
    }

    fn draw_rail(self, builder: &mut Builder) {
        self.beam(builder, self.width, -0.025, 0.16);
        self.beam(builder, self.width * 0.88, 0.16, 0.20);
        self.beam(builder, self.width * 0.82, 0.81, 0.86);
        self.beam(builder, self.width, 0.86, 0.925);
        self.beam(builder, self.width * 0.94, 0.925, RAIL_TOP);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let bays = (self.length() / 0.32).round().max(1.) as u16;
        for i in 1..bays {
            let [x, y, z] = self.at(f32::from(i) / f32::from(bays));
            // Square plinth and abacus frame a turned, vase-shaped stone spindle.
            for (half, low, high) in [(0.078, 0.16, 0.26), (0.071, 0.75, 0.85)] {
                builder.cube(
                    MARBLE,
                    [x - half, y - half, z + low],
                    [x + half, y + half, z + high],
                );
            }
            let profile = [
                (0.26, 0.068),
                (0.30, 0.064),
                (0.34, 0.045),
                (0.39, 0.060),
                (0.45, 0.079),
                (0.51, 0.080),
                (0.59, 0.058),
                (0.66, 0.035),
                (0.71, 0.039),
                (0.73, 0.060),
                (0.75, 0.060),
            ]
            .map(|(height, radius)| [z + height, radius]);
            revolved_profile(builder, MARBLE, [x, y], 1., 10, &profile);
        }
    }
}

struct Flight {
    slope: Span,
    risers: u16,
}

impl Flight {
    // Cross sections give the flight a continuous inclined soffit and closed risers.
    fn draw(&self, builder: &mut Builder) {
        let slope = self.slope;
        let across = (slope.end[1] - slope.start[1]).signum() * slope.width * 0.5;
        let cross = |t, z_offset| {
            let [x, y, z] = slope.at(t);
            [[x - across, y, z + z_offset], [x + across, y, z + z_offset]]
        };
        let rise = (slope.end[2] - slope.start[2]) / f32::from(self.risers);
        for i in 0..self.risers {
            let t = f32::from(i) / f32::from(self.risers);
            let next = f32::from(i + 1) / f32::from(self.risers);
            let [nose_l, nose_r] = cross(t, rise);
            let [back_l, back_r] = cross(next, 0.);
            let [front_l, front_r] = cross(t, 0.);
            let [low_l, low_r] = cross(t, -0.16);
            let [end_l, end_r] = cross(next, -0.16);
            for face in [
                [nose_l, nose_r, back_r, back_l],
                [front_l, front_r, nose_r, nose_l],
                [low_r, end_r, back_r, nose_r],
                [end_l, low_l, nose_l, back_l],
            ] {
                builder.face(MARBLE, face);
            }
        }
        let [foot_l, foot_r] = cross(0., -0.16);
        let [head_l, head_r] = cross(1., -0.16);
        let [start_l, start_r] = cross(0., 0.);
        let [end_l, end_r] = cross(1., 0.);
        for face in [
            [foot_l, head_l, head_r, foot_r],
            [foot_l, foot_r, start_r, start_l],
            [head_r, head_l, end_l, end_r],
        ] {
            builder.face(MARBLE, face);
        }
    }
}

impl GrandStair {
    pub(crate) fn new(stairs: &StaircaseLayout) -> Self {
        let steps: Vec<_> = stairs
            .landings
            .iter()
            .skip(1)
            .chain(&stairs.turn_landings)
            .copied()
            .collect();
        let mut stair = Self {
            landing_count: steps.len(),
            steps,
            flights: Vec::new(),
            rails: Vec::new(),
            arcades: Vec::new(),
            posts: Vec::new(),
        };
        let width = stairs.width;
        let span = stairs.span();
        let near = stairs.landing_depth;
        let far = near + stairs.run();
        let back = stairs.length();
        let inner = width + GRAND_FLIGHT_GAP;
        for (level, heights) in stairs.floor_heights.windows(2).enumerate() {
            let base = heights[0];
            let upper = heights[1];
            let half = stairs.turn_landings[level].max[2];
            let previous_half = level
                .checked_sub(1)
                .map_or(base, |i| stairs.turn_landings[i].max[2]);
            stair.arcades.push(LandingArcade::new(
                stairs,
                stairs.turn_landings[level],
                previous_half,
                back,
            ));
            stair.arcades.push(LandingArcade::new(
                stairs,
                stairs.landings[level + 1],
                base,
                near,
            ));
            stair.flight(stairs, [inner, span - inner], near, far, [base, half]);
            for lane in [[0., width], [span - width, span]] {
                stair.flight(stairs, lane, far, near, [half, upper]);
            }
            // Keep the full turning platform open between all three flight mouths.
            let left = 0.;
            let right = span;
            let rear = back - POST_HALF;
            for u in [left, right] {
                stair.rail(stairs.point(u, far, half), stairs.point(u, rear, half));
            }
            stair.rail(
                stairs.point(left, rear, half),
                stairs.point(right, rear, half),
            );

            let gallery_left = -width - POST_HALF;
            let gallery_right = span + width + POST_HALF;
            for (outside, flight_edge) in [(gallery_left, left), (gallery_right, right)] {
                stair.rail(
                    stairs.point(outside, near, upper),
                    stairs.point(flight_edge, near, upper),
                );
                stair.rail(
                    stairs.point(outside, near, upper),
                    stairs.point(outside, back + POST_HALF, upper),
                );
            }
            stair.rail(
                stairs.point(gallery_left, back + POST_HALF, upper),
                stairs.point(gallery_right, back + POST_HALF, upper),
            );
            if level + 2 == stairs.floor_heights.len() {
                stair.rail(
                    stairs.point(inner, near, upper),
                    stairs.point(span - inner, near, upper),
                );
            }
        }
        stair
    }

    fn rail(&mut self, start: [f32; 3], end: [f32; 3]) {
        self.rails.push(Span {
            start,
            end,
            width: 0.20,
        });
        for point in [start, end] {
            if !self.posts.contains(&point) {
                self.posts.push(point);
            }
        }
    }

    fn flight(
        &mut self,
        stairs: &StaircaseLayout,
        lane: [f32; 2],
        start: f32,
        end: f32,
        [base, top]: [f32; 2],
    ) {
        let [left, right] = lane;
        let dir = (end - start).signum();
        let mid = (left + right) * 0.5;
        self.flights.push(Flight {
            risers: stairs.risers_per_flight,
            slope: Span {
                start: stairs.point(mid, start, base),
                end: stairs.point(mid, end, top),
                width: right - left,
            },
        });
        for i in 0..stairs.risers_per_flight {
            let v = start + dir * f32::from(i) * stairs.going;
            let next = start + dir * f32::from(i + 1) * stairs.going;
            let z = base + f32::from(i + 1) * stairs.riser;
            self.steps.push(stairs.rectangle(
                [left, v.min(next), z - stairs.riser - 0.16],
                [right, v.max(next), z],
            ));
        }
        for u in [left, right] {
            self.rail(stairs.point(u, start, base), stairs.point(u, end, top));
        }
    }

    pub(crate) fn append_colliders(&self, boxes: &mut Vec<BoxCollider>) {
        boxes.extend_from_slice(&self.steps);
        for arcade in &self.arcades {
            arcade.append_colliders(boxes);
        }
        for rail in &self.rails {
            // Short collision sections follow a sloping rail without walling off the space beneath.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let n = ((rail.end[2] - rail.start[2]).abs() / 0.16).ceil().max(1.) as u16;
            for i in 0..n {
                let a = rail.at(f32::from(i) / f32::from(n));
                let b = rail.at(f32::from(i + 1) / f32::from(n));
                let pad = rail.width * 0.5;
                boxes.push(BoxCollider {
                    min: [
                        a[0].min(b[0]) - pad,
                        a[1].min(b[1]) - pad,
                        a[2].min(b[2]) - 0.025,
                    ],
                    max: [
                        a[0].max(b[0]) + pad,
                        a[1].max(b[1]) + pad,
                        a[2].max(b[2]) + RAIL_TOP,
                    ],
                });
            }
        }
        for &[x, y, z] in &self.posts {
            boxes.push(BoxCollider {
                min: [x - POST_HALF, y - POST_HALF, z],
                max: [x + POST_HALF, y + POST_HALF, z + 1.04],
            });
        }
    }

    pub(crate) fn generate(
        self,
        builder: &mut Builder,
        colliders: &mut Vec<BoxCollider>,
        supports: &mut Vec<BoxCollider>,
    ) {
        for bounds in &self.steps[..self.landing_count] {
            builder.cube(MARBLE, bounds.min, bounds.max);
        }
        for arcade in &self.arcades {
            arcade.draw(builder);
        }
        for flight in &self.flights {
            flight.draw(builder);
        }
        for rail in &self.rails {
            rail.draw_rail(builder);
        }
        for &[x, y, z] in &self.posts {
            for (half, low, high) in [
                (POST_HALF, 0., 0.18),
                (0.116, 0.18, 0.84),
                (0.13, 0.84, 0.90),
                (POST_HALF, 0.90, 0.99),
                (0.118, 0.99, 1.04),
            ] {
                builder.cube(
                    MARBLE,
                    [x - half, y - half, z + low],
                    [x + half, y + half, z + high],
                );
            }
        }

        // Project in building space so the veins continue across adjacent tread faces.
        let mesh = builder.mesh(MARBLE);
        for ((uv, p), n) in mesh.uvs.iter_mut().zip(&mesh.positions).zip(&mesh.normals) {
            let coordinates = if n[2].abs() > 0.7 {
                [p[0], p[1]]
            } else if n[0].abs() > n[1].abs() {
                [p[1], p[2]]
            } else {
                [p[0], p[2]]
            };
            *uv = coordinates.map(|v| v * 0.5);
        }
        self.append_colliders(colliders);
        supports.extend(self.steps);
    }
}
