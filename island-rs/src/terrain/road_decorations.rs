//! Grounded scenery along the final dry cart alignments and graded town streets.
mod obstacles;
mod routes;

use super::{
    Island,
    cart_track_surface::TRACK_HALF_WIDTH_METRES,
    roadside_fields::{
        geometry::{bounds, contains_convex},
        surface::Surface,
    },
};
use crate::{DecorationClearance, Vec2, Vec3, rng::Rng};
use obstacles::Obstacles;
use routes::Tracks;
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

#[derive(Deserialize)]
pub(crate) struct Request {
    seed: String,
    #[serde(default)]
    prefabs: Vec<Prefab>,
    #[serde(default)]
    blockers: Vec<DecorationClearance>,
    roadside_fields: Option<FieldPlan>,
    #[serde(default)]
    sign_positions: Vec<Sign>,
}

#[derive(Clone, Copy, Deserialize)]
struct Prefab {
    index: i32,
    kind: i32,
    half_length: f32,
    half_width: f32,
    #[serde(default)]
    random_yaw: bool,
    #[serde(default)]
    align_to_normal: bool,
}

impl Prefab {
    fn spin(self, random: Vec2) -> Vec2 {
        if self.random_yaw { random } else { Vec2::X }
    }

    fn half_extent(self, forward: Vec2, axis: Vec2) -> f32 {
        self.half_length * forward.dot(axis).abs()
            + self.half_width * forward.perp().dot(axis).abs()
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct FieldPlan {
    fields: Vec<Field>,
    walls: Vec<Wall>,
    gates: Vec<Gate>,
    bushes: Vec<Bush>,
}
#[derive(Deserialize)]
struct Field {
    outline: Vec<f32>,
}
#[derive(Deserialize)]
struct Wall {
    points: Vec<f32>,
}
#[derive(Deserialize)]
struct Gate {
    left: [f32; 3],
    right: [f32; 3],
}
#[derive(Deserialize)]
struct Bush {
    position: [f32; 3],
    clearance_radius: f32,
}
#[derive(Deserialize)]
struct Sign {
    position: [f32; 3],
    direction: [f32; 2],
}

#[derive(Debug, Default, Serialize, PartialEq)]
pub(crate) struct Plan {
    markers: Vec<Marker>,
}

#[derive(Debug, Serialize, PartialEq)]
struct Marker {
    id: String,
    position: [f32; 3],
    forward: [f32; 3],
    up: [f32; 3],
    prefab_index: i32,
}

fn xy(p: [f32; 3]) -> Vec2 {
    Vec2::new(p[0], p[1])
}

fn footprint(p: Vec2, axis: Vec2, length: f32, width: f32) -> [Vec2; 4] {
    footprint_offsets(p, axis * length, axis.perp() * width)
}

fn footprint_offsets(p: Vec2, along: Vec2, across: Vec2) -> [Vec2; 4] {
    [
        p - along - across,
        p + along - across,
        p + along + across,
        p - along + across,
    ]
}

fn mounted_forward(heading: Vec2, spin: Vec2, up: Vec3) -> Vec3 {
    // Lift the road bearing onto the support plane, preserving its horizontal direction.
    let forward = heading
        .extend(-heading.dot(up.truncate()) / up.z)
        .normalize();
    forward * spin.x + up.cross(forward) * spin.y
}

impl Island {
    pub(crate) fn plan_road_decorations(&self, request: &Request) -> Result<Plan, String> {
        let seed = request.seed.parse::<u64>().map_err(|e| e.to_string())?;
        for area in &request.blockers {
            area.validate()?;
        }
        let mut town = Vec::new();
        let mut cart = Vec::new();
        for &p in &request.prefabs {
            if p.index < 0
                || !p.half_length.is_finite()
                || !p.half_width.is_finite()
                || p.half_length <= 0.
                || p.half_width <= 0.
            {
                return Err("invalid road decoration prefab footprint or index".into());
            }
            match p.kind {
                0 => town.push(p),
                1 => cart.push(p),
                _ => return Err("unknown road decoration prefab kind".into()),
            }
        }
        if (town.is_empty() || !self.terrain.has_road_coverage())
            && (cart.is_empty() || !self.terrain.has_cart_tracks())
        {
            return Ok(Plan::default());
        }
        let tracks = Tracks::new(self.terrain.cart_track_runs());
        let mut planner = Planner {
            island: self,
            tracks: &tracks,
            surface: Surface::new(self, &request.blockers),
            obstacles: Obstacles::new(
                self.terrain.cart_bridge_clearance(),
                request.roadside_fields.as_ref(),
                &request.sign_positions,
            ),
            plan: Plan::default(),
            seed,
        };
        if !town.is_empty() {
            let mut rng = Rng::new(seed ^ 0x746f_776e);
            for (i, (ends, width, joined)) in self.terrain.paved_streets().enumerate() {
                planner.street(ends, width, joined, i, &town, &mut rng);
            }
        }
        if !cart.is_empty() {
            planner.cart_verges(&cart);
        }
        Ok(planner.plan)
    }
}

struct Planner<'a> {
    island: &'a Island,
    tracks: &'a Tracks,
    surface: Surface<'a>,
    obstacles: Obstacles,
    plan: Plan,
    seed: u64,
}

impl Planner<'_> {
    fn place(
        &mut self,
        prefab: Prefab,
        centre: Vec2,
        heading: Vec2,
        spin: Vec2,
        cap: Option<&[Vec2; 4]>,
        id: impl FnOnce() -> String,
    ) -> bool {
        let Some((position, normal)) = self.surface.prop_ground(centre) else {
            return false;
        };
        let up = if prefab.align_to_normal {
            normal
        } else {
            Vec3::Z
        };
        let forward = mounted_forward(heading, spin, up);
        let quad = footprint_offsets(
            centre,
            forward.truncate() * prefab.half_length,
            up.cross(forward).truncate() * prefab.half_width,
        );
        let [min, max] = bounds(&quad);
        let clashes_with_pavement = match cap {
            Some(boundary) => quad.iter().any(|&point| !contains_convex(boundary, point)),
            None => self
                .island
                .terrain
                .paved_footprint_overlaps(&quad, min, max),
        };
        if clashes_with_pavement
            || self.tracks.intersects(&quad)
            || self.obstacles.blocks(&quad)
            || self
                .surface
                .check_prop_support(&quad, position, up)
                .is_none()
        {
            return false;
        }
        self.obstacles.reserve(quad);
        self.plan.markers.push(Marker {
            id: format!("{:016x}-{}", self.seed, id()),
            position: position.to_array(),
            forward: forward.to_array(),
            up: up.to_array(),
            prefab_index: prefab.index,
        });
        true
    }

    fn verge(
        &mut self,
        centre: Vec2,
        tangent: Vec2,
        edge: f32,
        prefabs: &[Prefab],
        mut rng: Rng,
        id: impl Fn() -> String,
    ) -> bool {
        let inward = -tangent.perp() * random_sign(&mut rng);
        let random_spin = Vec2::from_angle(rng.range(0., TAU));
        let offset = rng.unit();
        for prefab in variants(prefabs, &mut rng) {
            let spin = prefab.spin(random_spin);
            let near = prefab.half_extent(spin.rotate(inward), inward) + 0.01;
            // Cart marker centres stay within three metres of the outer rut. Town
            // verges allow a wider prop when its whole footprint fits beside the street.
            let far = if prefab.kind == 1 { 3. } else { near + 3. };
            if near > far {
                continue;
            }
            let gap = (far - near).mul_add(offset, near);
            for gap in [gap, near, far] {
                for heading in [inward, -inward] {
                    let p = centre - heading * (edge + gap);
                    if self.place(prefab, p, heading, spin, None, &id) {
                        return true;
                    }
                }
            }
        }
        false
    }

    fn cart_verges(&mut self, prefabs: &[Prefab]) {
        let mut rng = Rng::new(self.seed ^ 0x6361_7274);
        let mut previous = 0.;
        let mut ordinal = 0;
        loop {
            let spacing = rng.range(25., 75.);
            let station = previous + spacing;
            let Some((_, _, portion)) = self.tracks.station(station) else {
                break;
            };
            let variation = rng.next_u64();
            // Retry on the same dry run. A bridge break or a branch boundary is not a shortcut.
            let mut accepted = station;
            for shift in [0., 2., -2., 5., -5.] {
                let distance = previous + (spacing + shift).clamp(25., 75.);
                if let Some((point, tangent, here)) = self.tracks.station(distance)
                    && here == portion
                    && self.verge(
                        point,
                        tangent,
                        TRACK_HALF_WIDTH_METRES,
                        prefabs,
                        Rng::new(variation),
                        || format!("cart-{ordinal}"),
                    )
                {
                    accepted = distance;
                    break;
                }
            }
            previous = accepted;
            ordinal += 1;
        }
    }

    fn street(
        &mut self,
        [a, b]: [Vec2; 2],
        width: f32,
        joined: [bool; 2],
        index: usize,
        prefabs: &[Prefab],
        rng: &mut Rng,
    ) {
        let length = a.distance(b);
        let Some(tangent) = (b - a).try_normalize() else {
            return;
        };
        let pavement = footprint((a + b) * 0.5, tangent, length * 0.5, width);
        for (end, (p, outward)) in [(a, -tangent), (b, tangent)].into_iter().enumerate() {
            if joined[end] || self.tracks.enters_cap(p, outward, width) {
                continue;
            }
            let inward = -outward;
            let curb = outward.perp();
            let random_spin = Vec2::from_angle(rng.range(0., TAU));
            for prefab in variants(prefabs, rng) {
                let spin = prefab.spin(random_spin);
                let facing = spin.rotate(inward);
                let half_across = prefab.half_extent(facing, curb);
                let half_along = prefab.half_extent(facing, outward);
                if half_across > width || 2. * half_along + 0.1 >= length {
                    continue;
                }
                let across = rng.range(-1., 1.) * (width - half_across);
                let centre = p + inward * (half_along + 0.05);
                if [across, -across, 0.].into_iter().any(|offset| {
                    self.place(
                        prefab,
                        centre + curb * offset,
                        inward,
                        spin,
                        Some(&pavement),
                        || format!("town-cap-{index}-{end}"),
                    )
                }) {
                    break;
                }
            }
        }
        let mut distance = rng.range(2., 22.);
        let mut ordinal = 0;
        while distance < length - 2. {
            let seed = rng.next_u64();
            for shift in [0., 2., -2.] {
                let along = distance + shift;
                if (0. ..length).contains(&along)
                    && self.verge(
                        a + tangent * along,
                        tangent,
                        width,
                        prefabs,
                        Rng::new(seed),
                        || format!("town-verge-{index}-{ordinal}"),
                    )
                {
                    break;
                }
            }
            ordinal += 1;
            distance += rng.range(14., 32.);
        }
    }
}

fn random_sign(rng: &mut Rng) -> f32 {
    if rng.unit() < 0.5 { -1. } else { 1. }
}

fn variants<'a>(prefabs: &'a [Prefab], rng: &mut Rng) -> impl Iterator<Item = Prefab> + 'a {
    let start = usize::try_from(rng.next_u64() % prefabs.len() as u64).expect("catalogue index");
    prefabs[start..].iter().chain(&prefabs[..start]).copied()
}

#[cfg(test)]
mod tests;
