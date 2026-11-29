use super::{FieldPlan, Sign, footprint, xy};
use crate::terrain::{
    cart_track_signs::{FOOTPRINT_RADIUS, FORWARD_CLEARANCE_OFFSET},
    roadside_fields::geometry::{bounds, edges, overlaps, segment_near},
    spatial_bins::SpatialBins,
};
use crate::{DecorationClearance, Vec2};

enum Obstacle {
    Rectangle([Vec2; 4]),
    Field(Vec<Vec2>),
    Segment(Vec2, Vec2, f32),
}

pub(super) struct Obstacles(SpatialBins<Obstacle>);

impl Obstacles {
    pub(super) fn new(
        bridges: &[DecorationClearance],
        fields: Option<&FieldPlan>,
        signs: &[Sign],
    ) -> Self {
        let mut obstacles = Self(SpatialBins::new());
        for bridge in bridges {
            let [length, width] = bridge.half_extents;
            obstacles.reserve(footprint(
                Vec2::from_array(bridge.centre),
                Vec2::from_angle(bridge.yaw),
                length,
                width,
            ));
        }
        for sign in signs {
            let start = xy(sign.position);
            let forward = Vec2::from_array(sign.direction).normalize_or_zero();
            obstacles.segment(
                start,
                start + forward * FORWARD_CLEARANCE_OFFSET,
                FOOTPRINT_RADIUS,
            );
        }
        if let Some(fields) = fields {
            obstacles.add_fields(fields);
        }
        obstacles
    }

    fn add_fields(&mut self, fields: &FieldPlan) {
        let points = |p: &[f32]| Vec2::new(p[0], p[1]);
        for field in &fields.fields {
            let polygon: Vec<_> = field.outline.chunks_exact(3).map(points).collect();
            if polygon.len() >= 3 {
                let [min, max] = bounds(&polygon);
                self.0.insert(min, max, Obstacle::Field(polygon));
            }
        }
        for wall in &fields.walls {
            let line = wall.points.chunks_exact(3).map(points);
            for (a, b) in line.clone().zip(line.skip(1)) {
                self.segment(a, b, 0.45);
            }
        }
        for gate in &fields.gates {
            let [a, b] = [gate.left, gate.right].map(xy);
            let across = b - a;
            let along = across.normalize_or_zero().perp();
            self.reserve(footprint(
                (a + b) * 0.5,
                along,
                5.5,
                across.length() * 0.5 + 0.3,
            ));
        }
        for bush in &fields.bushes {
            let p = xy(bush.position);
            self.segment(p, p, bush.clearance_radius);
        }
    }

    fn segment(&mut self, a: Vec2, b: Vec2, radius: f32) {
        self.0.insert(
            a.min(b) - radius,
            a.max(b) + radius,
            Obstacle::Segment(a, b, radius),
        );
    }

    pub(super) fn reserve(&mut self, quad: [Vec2; 4]) {
        let [min, max] = bounds(&quad);
        self.0.insert(min, max, Obstacle::Rectangle(quad));
    }

    pub(super) fn blocks(&self, quad: &[Vec2; 4]) -> bool {
        let [min, max] = bounds(quad);
        self.0.nearby(min, max).any(|item| match item {
            Obstacle::Rectangle(rect) => overlaps(quad, rect),
            Obstacle::Segment(a, b, radius) => segment_near(quad, *a, *b, *radius),
            // An outline follows a curved frontage and can be concave.
            Obstacle::Field(polygon) => {
                contains(polygon, quad[0])
                    || edges(polygon).any(|(a, b)| segment_near(quad, a, b, 0.))
            }
        })
    }
}

fn contains(polygon: &[Vec2], point: Vec2) -> bool {
    edges(polygon).fold(false, |inside, (a, b)| {
        let crosses = (a.y > point.y) != (b.y > point.y)
            && point.x < (b.x - a.x) * (point.y - a.y) / (b.y - a.y) + a.x;
        inside ^ crosses
    })
}
