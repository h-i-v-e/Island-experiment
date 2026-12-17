//! Stone breakwater sections and land abutments.

use super::{HarbourFrame, Survey, inside, smoothstep, stations};
use crate::{
    DecorationClearance, Mesh, Vec2, Vec3,
    sea_mask::{LAND_DISTANCE_RANGE_METRES, WaveShelter},
};

const FOUNDATION_EMBED: f32 = 0.55;
pub(super) const FOUNDATION_OUTSIDE: f32 = 3.55;
const FOUNDATION_INSIDE: f32 = -3.15;
const WALK_HEIGHT: f32 = 1.95;
const PARAPET_HEIGHT: f32 = 0.95;
const PROFILE_POINTS: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct WallArm {
    nodes: [Vec2; 5],
    root_height: f32,
}

pub(super) fn wave_shelter(
    walls: &[WallArm; 2],
    point: Vec2,
    mouth: f32,
    from_shore: f32,
) -> WaveShelter {
    const OUTSIDE_BAND: f32 = 10.;
    const GUIDE_RANGE: f32 = 24.;
    let first_root = walls[0].nodes[0].y.min(walls[1].nodes[0].y);
    if point.y < first_root - GUIDE_RANGE || point.y > mouth + GUIDE_RANGE + FOUNDATION_OUTSIDE {
        return WaveShelter::OPEN;
    }
    let [west, east] = walls.map(|arm| arm.easting_at(point.y));
    let inside = (point.x - west).min(east - point.x);
    let water_between_arms = smoothstep(-OUTSIDE_BAND, -FOUNDATION_OUTSIDE, inside)
        * from_shore
        * (1. - smoothstep(mouth - 12., mouth + 14., point.y));

    let distance = walls.iter().fold(f32::INFINITY, |distance, wall| {
        let [min, max] = wall.nodes.iter().fold(
            [Vec2::splat(f32::INFINITY), Vec2::splat(f32::NEG_INFINITY)],
            |[min, max], &node| [min.min(node), max.max(node)],
        );
        let padding = Vec2::splat(GUIDE_RANGE + FOUNDATION_OUTSIDE);
        if point.cmpge(min - padding).all() && point.cmple(max + padding).all() {
            distance.min((wall.distance_to(point) - FOUNDATION_OUTSIDE).max(0.))
        } else {
            distance
        }
    });
    let at_wall = 1. - smoothstep(1.5, OUTSIDE_BAND, distance);
    let wall_distance = if inside <= 0. && distance < GUIDE_RANGE {
        let fade = smoothstep(OUTSIDE_BAND, GUIDE_RANGE, distance);
        (LAND_DISTANCE_RANGE_METRES - distance).mul_add(fade, distance)
    } else {
        LAND_DISTANCE_RANGE_METRES
    };
    WaveShelter {
        suppression: water_between_arms.max(at_wall),
        wall_distance,
    }
}

impl WallArm {
    pub(super) fn offshore(
        survey: &Survey<'_, impl Fn(Vec2) -> Option<f32>>,
        frame: HarbourFrame,
        nodes: [Vec2; 5],
    ) -> Option<Self> {
        // Include the flared base while checking that the detached wall stays in water.
        for [start, end] in nodes.windows(2).map(|pair| [pair[0], pair[1]]) {
            let length = start.distance(end);
            let tangent = (end - start) / length;
            for along in stations(0., length, 2.) {
                let centre = start + tangent * along;
                for offset in [-FOUNDATION_OUTSIDE, 0., FOUNDATION_OUTSIDE] {
                    let point = centre + tangent.perp() * offset;
                    if survey.height(frame.point(point.x, point.y))? > survey.sea_level {
                        return None;
                    }
                }
            }
        }
        Some(Self {
            nodes,
            root_height: survey.sea_level + WALK_HEIGHT,
        })
    }

    pub(super) fn distance_to(&self, point: Vec2) -> f32 {
        self.nodes
            .windows(2)
            .map(|pair| {
                let segment = pair[1] - pair[0];
                let t = ((point - pair[0]).dot(segment) / segment.length_squared()).clamp(0., 1.);
                (pair[0] + segment * t).distance(point)
            })
            .fold(f32::INFINITY, f32::min)
    }

    pub(super) fn fit(
        survey: &Survey<'_, impl Fn(Vec2) -> Option<f32>>,
        frame: HarbourFrame,
        across: [f32; 5],
        along: [f32; 4],
        shoreline_allowed: &impl Fn(Vec2) -> bool,
    ) -> Option<Self> {
        let (root, root_height) = land_abutment(survey, frame, across[0], shoreline_allowed)?;
        let [first, elbow, bend, mouth] = along;
        let [root_x, first_x, elbow_x, bend_x, mouth_x] = across;
        let arm = Self {
            nodes: [
                Vec2::new(root_x, root),
                Vec2::new(first_x, first),
                Vec2::new(elbow_x, elbow),
                Vec2::new(bend_x, bend),
                Vec2::new(mouth_x, mouth),
            ],
            root_height,
        };
        let clearance = Vec2::splat(FOUNDATION_OUTSIDE + 1.);
        if !arm.nodes.iter().all(|node| {
            let point = frame.point(node.x, node.y);
            inside(point - clearance, survey.bounds) && inside(point + clearance, survey.bounds)
        }) {
            return None;
        }
        let offshore = stations(root + 8., mouth, 3.).all(|y| {
            survey
                .height(frame.point(arm.easting_at(y), y))
                .is_some_and(|height| height <= survey.sea_level + 0.25)
        });
        offshore.then_some(arm)
    }

    pub(super) fn easting_at(&self, along: f32) -> f32 {
        self.nodes
            .windows(2)
            .find(|pair| along < pair[1].y)
            .map_or(self.nodes[4].x, |pair| {
                let t = ((along - pair[0].y) / (pair[1].y - pair[0].y)).max(0.);
                (pair[1].x - pair[0].x).mul_add(t, pair[0].x)
            })
    }

    pub(super) fn widest_x(&self) -> f32 {
        self.nodes
            .iter()
            .map(|node| node.x)
            .max_by(|a, b| a.abs().total_cmp(&b.abs()))
            .expect("each breakwater has nodes")
    }

    pub(super) fn land_clearance(&self, frame: HarbourFrame) -> DecorationClearance {
        let root = self.nodes[0];
        let offshore = root.y + 17.;
        let start = frame.point(root.x, root.y);
        let end = frame.point(self.easting_at(offshore), offshore);
        let reach = end - start;
        DecorationClearance {
            centre: start.midpoint(end).to_array(),
            half_extents: [reach.length() * 0.5 + 2., FOUNDATION_OUTSIDE + 1.],
            yaw: reach.to_angle(),
        }
    }

    pub(super) fn build(
        &self,
        frame: HarbourFrame,
        sea: f32,
        sample: &impl Fn(Vec2) -> Option<f32>,
        mesh: &mut Mesh,
    ) -> Option<()> {
        let directions: [Vec2; 4] =
            std::array::from_fn(|i| (self.nodes[i + 1] - self.nodes[i]).normalize());
        let mut previous = self.profile(frame, sea, sample, self.nodes[0], directions[0], 0.)?;
        previous.cap(mesh, -frame.vector(directions[0]).extend(0.));
        let mut walked = 0.;
        for (segment, direction) in directions.into_iter().enumerate() {
            let start = self.nodes[segment];
            let end = self.nodes[segment + 1];
            let distance = start.distance(end);
            let next_direction = directions.get(segment + 1).copied().unwrap_or(direction);
            let end_normal = joint_normal(direction, next_direction);
            for step in stations(0., distance, 2.).skip(1) {
                let at_end = step >= distance;
                let point = if at_end {
                    end
                } else {
                    start + direction * step
                };
                let tangent = if at_end { end_normal } else { direction };
                let next = self.profile(frame, sea, sample, point, tangent, walked + step)?;
                previous.connect(next, mesh);
                previous = next;
            }
            walked += distance;
        }
        previous.cap(mesh, frame.vector(directions[3]).extend(0.));
        Some(())
    }

    fn profile(
        &self,
        frame: HarbourFrame,
        sea: f32,
        sample: &impl Fn(Vec2) -> Option<f32>,
        centre: Vec2,
        tangent: Vec2,
        station: f32,
    ) -> Option<Profile> {
        let point = frame.point(centre.x, centre.y);
        let outside = frame.vector(-tangent.perp() * centre.x.signum());
        let walk_grade = smoothstep(0., 17., station);
        let deck = (sea + WALK_HEIGHT - self.root_height).mul_add(walk_grade, self.root_height);
        let crest = deck + PARAPET_HEIGHT * smoothstep(-1.5, 13., station);
        let foundation = [FOUNDATION_OUTSIDE, 1.6, 0., -1.6, FOUNDATION_INSIDE]
            .into_iter()
            .try_fold(deck - 0.6, |low, x| {
                let height = sample(point + outside * x)?;
                height.is_finite().then_some(low.min(height))
            })?
            - FOUNDATION_EMBED;
        let places = [
            (FOUNDATION_OUTSIDE, foundation),
            (FOUNDATION_INSIDE, foundation),
            (-2.72, deck - 0.32),
            (-2.63, deck),
            (1.32, deck),
            (1.44, crest),
            (2.37, crest),
            (2.55, deck),
            (2.78, deck),
            (2.92, deck - 0.32),
        ];
        Some(Profile {
            ring: places.map(|(x, height)| (point + outside * x).extend(height)),
            outside: outside.extend(0.).normalize(),
            station,
        })
    }
}

fn joint_normal(incoming: Vec2, outgoing: Vec2) -> Vec2 {
    let bisector = (incoming + outgoing).normalize();
    bisector / bisector.dot(incoming)
}

fn land_abutment(
    survey: &Survey<'_, impl Fn(Vec2) -> Option<f32>>,
    frame: HarbourFrame,
    across: f32,
    shoreline_allowed: &impl Fn(Vec2) -> bool,
) -> Option<(f32, f32)> {
    let upper_beach = survey.sea_level + 0.85;
    let sample = |along| survey.height(frame.point(across, along));
    let mut wet = 30.;
    if sample(wet)? >= upper_beach {
        return None;
    }
    for distance in (1_u16..=38).map(f32::from) {
        let mut dry = 30. - 2. * distance;
        if sample(dry)? < upper_beach {
            wet = dry;
            continue;
        }
        for _ in 0..5 {
            let middle = dry.midpoint(wet);
            if sample(middle)? < upper_beach {
                wet = middle;
            } else {
                dry = middle;
            }
        }
        let edge_samples = [FOUNDATION_INSIDE, 0., FOUNDATION_OUTSIDE]
            .map(|x| frame.point(x.mul_add(across.signum(), across), dry));
        if !edge_samples.into_iter().all(shoreline_allowed) {
            return None;
        }
        let heights = edge_samples.map(|point| survey.height(point));
        let [Some(left), Some(mid), Some(right)] = heights else {
            return None;
        };
        if left.min(right) < survey.sea_level + 0.15 || left.max(right) - mid > 0.6 {
            return None;
        }
        // Start under the natural surface so the first tread has a solid land join.
        return Some((dry, left.min(mid).min(right) - 0.05));
    }
    None
}

#[derive(Clone, Copy)]
struct Profile {
    ring: [Vec3; PROFILE_POINTS],
    outside: Vec3,
    station: f32,
}

impl Profile {
    fn connect(self, next: Self, mesh: &mut Mesh) {
        for edge in 0..PROFILE_POINTS {
            let end = (edge + 1) % PROFILE_POINTS;
            let [near_start, near_end] = [self.ring[edge], self.ring[end]];
            let [far_start, far_end] = [next.ring[edge], next.ring[end]];
            let profile_edge = near_end - near_start;
            let outward = self.outside * -profile_edge.z + Vec3::Z * profile_edge.dot(self.outside);
            let transverse = |start: Vec3, stop: Vec3| {
                if profile_edge.z.abs() > profile_edge.dot(self.outside).abs() {
                    [start.z, stop.z]
                } else {
                    [0., start.distance(stop)]
                }
            };
            let [first, second] =
                transverse(near_start, near_end).map(|v| Vec2::new(self.station, v));
            let [fourth, third] =
                transverse(far_start, far_end).map(|v| Vec2::new(next.station, v));
            triangle(
                mesh,
                [near_start, near_end, far_end],
                [first, second, third],
                outward,
            );
            triangle(
                mesh,
                [near_start, far_end, far_start],
                [first, third, fourth],
                outward,
            );
        }
    }

    fn cap(self, mesh: &mut Mesh, outward: Vec3) {
        let center = (self.ring[0] + self.ring[1] + self.ring[3] + self.ring[8]) * 0.25;
        let uv = |point: Vec3| Vec2::new(point.dot(self.outside), point.z);
        let mut face = |points: [Vec3; 3]| triangle(mesh, points, points.map(uv), outward);
        let body = [0, 1, 2, 3, 4, 7, 8, 9];
        for (start, end) in body.into_iter().zip(body.into_iter().cycle().skip(1)) {
            face([center, self.ring[start], self.ring[end]]);
        }
        for indices in [[4, 5, 6], [4, 6, 7]] {
            face(indices.map(|index| self.ring[index]));
        }
    }
}

fn triangle(mesh: &mut Mesh, mut points: [Vec3; 3], mut uv: [Vec2; 3], outward: Vec3) {
    let Some(mut normal) = (points[1] - points[0])
        .cross(points[2] - points[0])
        .try_normalize()
    else {
        return;
    };
    if normal.dot(outward) < 0. {
        points.swap(1, 2);
        uv.swap(1, 2);
        normal = -normal;
    }
    let base = u32::try_from(mesh.vertices.len()).expect("bounded breakwater mesh");
    mesh.vertices.extend(points);
    mesh.normals.extend([normal; 3]);
    mesh.uv.extend(uv);
    mesh.triangles.extend([base, base + 1, base + 2]);
}
