//! Terrain-fitted quay and oak pile work in the island's Z-up metre coordinates.

use super::PierLayout;
use super::quay::{BACK, BRIDGE_ACROSS, FRONT, HALF_WIDTH};
use crate::{Mesh, Vec2, Vec3};
use serde::Serialize;

const FOUNDATION_EMBED: f32 = 0.45;
const COPING_DEPTH: f32 = 0.26;
const COPING_OVERHANG: f32 = 0.08;
const PILE_BAY: f32 = 3.35;
const PILE_INSET: f32 = 0.42;
const DECK_THICKNESS: f32 = 0.27;
const FENDER_PROJECTION: f32 = 0.19;
const STAIR_WIDTH: f32 = 1.02;
const BERTH_WALK_INSET: f32 = 0.43;
const CARGO_WALK_INSET: f32 = 1.14;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct PierPropPoint {
    pub position: Vec3,
    pub heading: Vec2,
    pub kind: &'static str,
}

#[derive(Debug, Default)]
pub struct PierMeshes {
    pub timber: Mesh,
    pub stone: Mesh,
    pub metal: Mesh,
    pub coarse_timber: Mesh,
    pub coarse_stone: Mesh,
    pub collision: Mesh,
    pub navigation: Mesh,
    pub prop_points: Vec<PierPropPoint>,
}

/// Builds the fixed pier structure. The terrain callback supplies load-bearing elevations.
#[must_use]
pub fn build_pier_meshes(
    layout: &PierLayout,
    sample: &impl Fn(Vec2) -> Option<f32>,
) -> Option<PierMeshes> {
    let frame = Frame::new(layout)?;
    let mut meshes = PierMeshes::default();
    build_quay(&mut meshes, frame, sample)?;
    build_deck(&mut meshes, frame);
    build_bents(&mut meshes, frame, sample)?;
    let berth_station = (layout.berth.position.truncate() - layout.shore).dot(frame.axis);
    build_moorings(&mut meshes, frame, berth_station, layout.berth.length);
    build_walkway(&mut meshes.navigation, frame);
    meshes.prop_points = prop_points(frame, berth_station);

    append_mesh(&mut meshes.collision, &meshes.coarse_stone);
    append_mesh(&mut meshes.collision, &meshes.coarse_timber);
    for mesh in [
        &mut meshes.timber,
        &mut meshes.stone,
        &mut meshes.metal,
        &mut meshes.coarse_timber,
        &mut meshes.coarse_stone,
        &mut meshes.collision,
        &mut meshes.navigation,
    ] {
        mesh.vertices.iter_mut().for_each(|v| *v = frame.world(*v));
        mesh.normals.iter_mut().for_each(|n| *n = frame.rotate(*n));
    }
    Some(meshes)
}

#[derive(Clone, Copy)]
struct Frame {
    shore: Vec2,
    axis: Vec2,
    tip: f32,
    deck: f32,
    sea: f32,
    edge: f32,
    berth_side: f32,
}

impl Frame {
    fn new(layout: &PierLayout) -> Option<Self> {
        let axis = layout.axis.try_normalize()?;
        let start = layout.start.truncate() - layout.shore;
        let end = layout.end - layout.shore;
        let inland = start.dot(axis);
        let tip = end.dot(axis);
        let sea = layout.berth.position.z;
        if !layout.start.is_finite()
            || !layout.berth.position.is_finite()
            || !(0.2..=8.).contains(&(layout.deck_height - sea))
            || !layout.berth.length.is_finite()
            || !(3. ..=12.).contains(&layout.width)
            || !(-256. ..=-0.05).contains(&inland)
            || !(8. ..=512.).contains(&tip)
            || start.dot(axis.perp()).abs() > 0.05
            || end.dot(axis.perp()).abs() > 0.05
            || !layout.berth_side.is_finite()
            || layout.berth_side.abs() <= f32::EPSILON
        {
            return None;
        }
        Some(Self {
            shore: layout.shore,
            axis,
            tip,
            deck: layout.deck_height,
            sea,
            edge: layout.width * 0.5,
            berth_side: layout.berth_side.signum(),
        })
    }

    fn rotate(self, point: Vec3) -> Vec3 {
        (self.axis * point.x + self.axis.perp() * point.y).extend(point.z)
    }

    fn world(self, point: Vec3) -> Vec3 {
        self.shore.extend(0.) + self.rotate(point)
    }

    fn ground(self, sample: &impl Fn(Vec2) -> Option<f32>, x: f32, y: f32) -> Option<f32> {
        sample(self.world(Vec3::new(x, y, 0.)).truncate()).filter(|z| z.is_finite())
    }

    fn footing(
        self,
        sample: &impl Fn(Vec2) -> Option<f32>,
        x: f32,
        y: f32,
        half: Vec2,
    ) -> Option<f32> {
        let ground = self.ground(sample, x, y)?;
        [
            (-half.x, -half.y),
            (half.x, -half.y),
            (half.x, half.y),
            (-half.x, half.y),
        ]
        .into_iter()
        .try_fold(ground, |low, (dx, dy)| {
            Some(low.min(self.ground(sample, x + dx, y + dy)?))
        })
    }
}

fn build_quay(
    meshes: &mut PierMeshes,
    frame: Frame,
    sample: &impl Fn(Vec2) -> Option<f32>,
) -> Option<()> {
    // Bury the whole plinth below the lowest perimeter sounding so a headland
    // on one side cannot leave the opposite corner suspended over deep water.
    let bottom = stations(BACK, FRONT, 1.)
        .flat_map(|x| [(x, -HALF_WIDTH), (x, HALF_WIDTH)])
        .chain(stations(-HALF_WIDTH, HALF_WIDTH, 1.).flat_map(|y| [(BACK, y), (FRONT, y)]))
        .try_fold(frame.sea - 2., |low, (x, y)| {
            Some(low.min(frame.ground(sample, x, y)? - FOUNDATION_EMBED))
        })?;

    let base = quay_ring(frame, bottom, COPING_OVERHANG);
    let shoulder = quay_ring(
        frame,
        frame.deck - COPING_DEPTH - COPING_OVERHANG,
        COPING_OVERHANG,
    );
    let lip = quay_ring(frame, frame.deck - COPING_DEPTH, 0.);
    let top = quay_ring(frame, frame.deck, 0.);
    for mesh in [&mut meshes.coarse_stone, &mut meshes.stone] {
        close_ring(mesh, base, -Vec3::Z);
        join_rings(mesh, base, shoulder);
        join_rings(mesh, shoulder, lip);
        join_rings(mesh, lip, top);
        close_ring(mesh, top, Vec3::Z);
    }
    // Keep the underwater foundations and the buried back plain. Only the
    // near mesh needs individual dressed stones in the exposed wall and returns.
    for [a, b] in [[0, 1], [1, 4], [4, 5]] {
        add_stone_courses(
            &mut meshes.stone,
            shoulder[a],
            shoulder[b],
            frame.sea - 0.65,
        );
    }
    build_quay_steps(meshes, frame, sample)
}

// Counter-clockwise outline with matching vertices at both edges of the timber
// pier. All levels of detail and the collider share the same flat top and seam.
fn quay_ring(frame: Frame, z: f32, inset: f32) -> [Vec3; 8] {
    let front = FRONT - inset;
    let w = HALF_WIDTH - inset;
    [
        Vec3::new(BACK, -w, z),
        Vec3::new(front, -w, z),
        Vec3::new(front, -frame.edge, z),
        Vec3::new(front, frame.edge, z),
        Vec3::new(front, w, z),
        Vec3::new(BACK, w, z),
        Vec3::new(BACK, frame.edge, z),
        Vec3::new(BACK, -frame.edge, z),
    ]
}

fn close_ring(mesh: &mut Mesh, ring: [Vec3; 8], normal: Vec3) {
    for indices in [[0, 1, 2, 7], [7, 2, 3, 6], [6, 3, 4, 5]] {
        quad(mesh, indices.map(|i| ring[i]), normal, Vec3::Y);
    }
}

fn join_rings(mesh: &mut Mesh, lower: [Vec3; 8], upper: [Vec3; 8]) {
    for i in 0..lower.len() {
        let j = (i + 1) % lower.len();
        let along = (lower[j] - lower[i]).normalize();
        quad(
            mesh,
            [lower[i], lower[j], upper[j], upper[i]],
            along.cross(Vec3::Z),
            along,
        );
    }
}

fn add_stone_courses(mesh: &mut Mesh, start: Vec3, end: Vec3, bottom: f32) {
    let along = (end - start).normalize();
    let outward = along.cross(Vec3::Z);
    let height = start.z - bottom;
    let rows = divisions(height, 0.43);
    let columns = divisions(start.distance(end), 1.08);
    let point = |column: f32, depth: f32| {
        start.lerp(end, column / f32::from(columns)) - Vec3::Z * (depth * height / f32::from(rows))
    };

    for row in 0..rows {
        let top = f32::from(row) + 0.04;
        let bottom = f32::from(row) + 0.96;
        let stagger = if row % 2 == 0 { 0. } else { 0.5 };
        for column in 0..=columns {
            let station = f32::from(column) - stagger;
            let left = station.max(0.) + 0.014;
            let right = (station + 1.).min(f32::from(columns)) - 0.014;
            if right > left {
                let block = [
                    point(left, bottom),
                    point(right, bottom),
                    point(right, top),
                    point(left, top),
                ];
                let variant = f32::from((row * 3 + column * 5) % 7) / 6.;
                beveled_stone(mesh, block, outward, along, variant);
            }
        }
    }
}

fn beveled_stone(mesh: &mut Mesh, base: [Vec3; 4], outward: Vec3, along: Vec3, variant: f32) {
    let center = (base[0] + base[1] + base[2] + base[3]) * 0.25;
    let bevel = variant.mul_add(0.09, 0.08);
    let relief = outward * variant.mul_add(0.022, 0.023);
    let face = base.map(|v| v.lerp(center, bevel) + relief);
    quad(mesh, face, outward, along);
    for i in 0..4 {
        let j = (i + 1) % 4;
        let edge_normal = (base[i] + base[j]) * 0.5 - center + relief;
        quad(
            mesh,
            [base[i], base[j], face[j], face[i]],
            edge_normal,
            along,
        );
    }
}

fn build_quay_steps(
    meshes: &mut PierMeshes,
    frame: Frame,
    sample: &impl Fn(Vec2) -> Option<f32>,
) -> Option<()> {
    let side = -frame.berth_side;
    let y = side * (frame.edge + STAIR_WIDTH * 0.5);
    let low = frame.sea - 0.26;
    let rise = frame.deck - low;
    let steps = divisions(rise, 0.19);
    let run = 0.32;
    // Tuck the top step under the coping so no slit opens behind the stairs
    // when viewed from sea level. The lowest is within reach at low water.
    let mut start = FRONT - COPING_OVERHANG;
    for step in 0..steps {
        let end = f32::from(step + 1).mul_add(run, FRONT);
        let top = frame.deck - f32::from(step + 1) * rise / f32::from(steps);
        let bottom = frame
            .footing(
                sample,
                f32::midpoint(start, end),
                y,
                Vec2::new((end - start) * 0.5, STAIR_WIDTH * 0.5),
            )?
            .min(low)
            - FOUNDATION_EMBED;
        for mesh in [&mut meshes.stone, &mut meshes.coarse_stone] {
            let middle = (top + bottom) * 0.5;
            beam(
                mesh,
                Vec3::new(start, y, middle),
                Vec3::new(end, y, middle),
                STAIR_WIDTH,
                top - bottom,
                Vec3::Y,
            );
        }
        start = end;
    }
    Some(())
}

fn build_deck(meshes: &mut PierMeshes, frame: Frame) {
    let width = frame.tip - FRONT;
    let middle = f32::midpoint(FRONT, frame.tip);
    for (mesh, recess) in [(&mut meshes.timber, 0.09), (&mut meshes.coarse_timber, 0.)] {
        let depth = DECK_THICKNESS - recess;
        let z = frame.deck - recess - depth * 0.5;
        beam(
            mesh,
            Vec3::new(middle, -frame.edge, z),
            Vec3::new(middle, frame.edge, z),
            width,
            depth,
            Vec3::X,
        );
    }

    // Adjoining decks share the exact stone/wood seam. The thin seams reveal the lining below.
    let count = divisions(frame.tip - FRONT, 0.31);
    let pitch = (frame.tip - FRONT) / f32::from(count);
    for plank in 0..count {
        let x = f32::from(plank).mul_add(pitch, FRONT);
        let before = if plank == 0 { 0. } else { 0.006 };
        let last = if plank + 1 == count {
            frame.tip
        } else {
            x + pitch - 0.006
        };
        let center = (x + before + last) * 0.5;
        let z = frame.deck - 0.045;
        beam(
            &mut meshes.timber,
            Vec3::new(center, -frame.edge, z),
            Vec3::new(center, frame.edge, z),
            last - x - before,
            0.09,
            Vec3::X,
        );
    }

    let z = frame.deck - 0.37;
    for lateral in [-0.76, -0.26, 0.26, 0.76] {
        let y = frame.edge * lateral;
        for mesh in [&mut meshes.timber, &mut meshes.collision] {
            beam(
                mesh,
                Vec3::new(FRONT - 0.08, y, z),
                Vec3::new(frame.tip, y, z),
                0.22,
                0.25,
                Vec3::Y,
            );
        }
    }
}

#[derive(Clone, Copy)]
struct Bent {
    station: f32,
    bottom: [Vec3; 2],
    top: [Vec3; 2],
}

impl Bent {
    fn new(frame: Frame, sample: &impl Fn(Vec2) -> Option<f32>, station: f32) -> Option<Self> {
        let inset = frame.edge - PILE_INSET;
        let top = [-inset, inset].map(|y| Vec3::new(station, y, frame.deck - 0.34));
        let bottom = |side: f32| {
            let y = (inset + 0.13) * side;
            let x = side.mul_add(0.06, station);
            let ground = frame
                .footing(sample, x, y, Vec2::splat(0.18))?
                .min(frame.deck - 0.82);
            Some(Vec3::new(x, y, ground - FOUNDATION_EMBED))
        };
        Some(Self {
            station,
            bottom: [bottom(-1.)?, bottom(1.)?],
            top,
        })
    }

    fn add_to(self, mesh: &mut Mesh, frame: Frame) {
        for (bottom, top) in self.bottom.into_iter().zip(self.top) {
            beam(mesh, bottom, top, 0.34, 0.31, Vec3::X);
        }

        let z = frame.deck - 0.49;
        beam(
            mesh,
            Vec3::new(self.station, -frame.edge, z),
            Vec3::new(self.station, frame.edge, z),
            0.31,
            0.30,
            Vec3::X,
        );

        let y = frame.berth_side * (frame.edge + FENDER_PROJECTION - 0.13);
        let bottom = frame.sea - 0.84;
        if bottom < frame.deck - 0.05 {
            beam(
                mesh,
                Vec3::new(self.station, y, bottom),
                Vec3::new(self.station, y, frame.deck - 0.05),
                0.24,
                0.26,
                Vec3::X,
            );
        }
    }

    fn brace_end(self, index: usize, low_z: f32) -> Vec3 {
        let a = self.bottom[index];
        let b = self.top[index];
        a.lerp(b, ((low_z - a.z) / (b.z - a.z)).max(0.14))
    }

    fn cross_brace(self, mesh: &mut Mesh, frame: Frame) {
        let low_z = frame.sea - 0.84;
        for (low, high) in [(0, 1), (1, 0)] {
            let a = self.brace_end(low, low_z);
            let b = self.top[high] - Vec3::Z * 0.21;
            if b.z - a.z > 0.44 {
                beam(mesh, a, b, 0.15, 0.18, Vec3::X);
            }
        }
    }
}

fn build_bents(
    meshes: &mut PierMeshes,
    frame: Frame,
    sample: &impl Fn(Vec2) -> Option<f32>,
) -> Option<()> {
    let first = FRONT + 0.84;
    let last = frame.tip - 0.43;
    let mut previous: Option<Bent> = None;
    for (index, x) in stations(first, last, PILE_BAY).enumerate() {
        let bent = Bent::new(frame, sample, x)?;
        bent.add_to(&mut meshes.timber, frame);
        bent.add_to(&mut meshes.coarse_timber, frame);
        bent.cross_brace(&mut meshes.timber, frame);
        if index % 2 == 0 {
            bent.cross_brace(&mut meshes.coarse_timber, frame);
        } else {
            bent.cross_brace(&mut meshes.collision, frame);
        }
        if let Some(prior) = previous {
            for side in 0..2 {
                let (low, high) = if index % 2 == side {
                    (prior, bent)
                } else {
                    (bent, prior)
                };
                let a = low.brace_end(side, frame.sea - 1.04);
                let b = high.top[side] - Vec3::Z * 0.22;
                if b.z - a.z > 0.55 {
                    for mesh in [&mut meshes.timber, &mut meshes.collision] {
                        beam(mesh, a, b, 0.15, 0.18, Vec3::Y);
                    }
                }
            }
        }
        previous = Some(bent);
    }
    Some(())
}

fn build_moorings(meshes: &mut PierMeshes, frame: Frame, center: f32, length: f32) {
    let reach = (length * 0.48).max(2.25);
    let end = frame.tip - 0.47;
    let start = FRONT + 0.56;
    // Leave space at midships for a gangway, paired with fittings toward the bow and stern.
    for x in [(center - reach).max(start), (center + reach).min(end)] {
        if !(start..=end).contains(&x) || (x - center).abs() < 1.65 {
            continue;
        }
        let base = Vec3::new(x, frame.berth_side * (frame.edge - 0.23), frame.deck - 0.47);
        let top = base + Vec3::Z * 1.13;
        for mesh in [&mut meshes.timber, &mut meshes.coarse_timber] {
            beam(mesh, base, top, 0.32, 0.32, Vec3::X);
        }
        beam(
            &mut meshes.metal,
            top - Vec3::Z * 0.13,
            top - Vec3::Z * 0.065,
            0.336,
            0.336,
            Vec3::X,
        );
        let ring_center = top - Vec3::Z * 0.26 + Vec3::Y * frame.berth_side * 0.177;
        iron_ring(&mut meshes.metal, ring_center);
    }
}

fn iron_ring(mesh: &mut Mesh, center: Vec3) {
    const AROUND: u16 = 12;
    const TUBE: u16 = 5;
    let radial = |angle| {
        let (sin, cos) = circle(angle, AROUND).sin_cos();
        Vec3::new(cos, 0., sin)
    };
    let outward_at = |ray, side| {
        let (sin, cos) = circle(side, TUBE).sin_cos();
        ray * cos + Vec3::Y * sin
    };
    let position = |ray, side| center + ray * 0.10 + outward_at(ray, side) * 0.023;
    for angle in 0..AROUND {
        let a = radial(angle);
        let b = radial(angle + 1);
        let middle = (a + b).normalize();
        for tube in 0..TUBE {
            let out = outward_at(middle, tube) + outward_at(middle, tube + 1);
            let corners = [
                position(a, tube),
                position(b, tube),
                position(b, tube + 1),
                position(a, tube + 1),
            ];
            quad_split(mesh, corners, out, b - a);
        }
    }
}

fn circle(index: u16, count: u16) -> f32 {
    f32::from(index % count) / f32::from(count) * std::f32::consts::TAU
}

fn build_walkway(mesh: &mut Mesh, frame: Frame) {
    let berth = frame.berth_side * (frame.edge - BERTH_WALK_INSET);
    let offside = -frame.berth_side * (frame.edge - CARGO_WALK_INSET);
    let outboard = -frame.berth_side * HALF_WIDTH;
    let at = |x, y| Vec3::new(x, y, frame.deck);
    // Keep the whole edge of the timber throat shared with the apron. The
    // outer lane remains clear of cargo, bollards and the mooring posts.
    for [a, b, left, right] in [
        [BACK, FRONT, -outboard, berth],
        [BACK, FRONT, berth, offside],
        [FRONT, frame.tip, berth, offside],
    ] {
        quad(
            mesh,
            [at(a, left), at(b, left), at(b, right), at(a, right)],
            Vec3::Z,
            Vec3::X,
        );
    }

    // A matching front edge allows the optional breakwater walk to join
    // without a T-junction or a change to the street edge at the back.
    let [near, far] = BRIDGE_ACROSS.map(|y| -frame.berth_side * y);
    let corner = at(BACK, outboard);
    for [a, b] in [[offside, near], [near, far], [far, outboard]] {
        face(mesh, [corner, at(FRONT, a), at(FRONT, b)], Vec3::Z, Vec3::X);
    }
    face(
        mesh,
        [corner, at(BACK, offside), at(FRONT, offside)],
        Vec3::Z,
        Vec3::X,
    );
}

fn prop_points(frame: Frame, berth_station: f32) -> Vec<PierPropPoint> {
    let first = FRONT + 1.15;
    let last = (berth_station - 3.).min(frame.tip * 0.48);
    let y = -frame.berth_side * (frame.edge - 0.62);
    [first, first + 2.25, first + 4.5]
        .into_iter()
        .take_while(|x| *x < last)
        .map(|x| PierPropPoint {
            position: frame.world(Vec3::new(x, y, frame.deck)),
            heading: frame.axis,
            kind: "cargo",
        })
        .collect()
}

fn beam(mesh: &mut Mesh, start: Vec3, end: Vec3, width: f32, depth: f32, width_axis: Vec3) {
    let Some(axis) = (end - start).try_normalize() else {
        return;
    };
    let lateral = (width_axis - axis * width_axis.dot(axis)).normalize();
    let u = lateral * (width * 0.5);
    let v = axis.cross(lateral) * (depth * 0.5);
    let corners = [-u - v, u - v, u + v, -u + v];
    quad(mesh, corners.map(|offset| start + offset), -axis, lateral);
    quad(mesh, corners.map(|offset| end + offset), axis, lateral);
    for i in 0..4 {
        let j = (i + 1) % 4;
        let outside = corners[i] + corners[j];
        quad(
            mesh,
            [
                start + corners[i],
                end + corners[i],
                end + corners[j],
                start + corners[j],
            ],
            outside,
            axis,
        );
    }
}

fn quad(mesh: &mut Mesh, points: [Vec3; 4], outward: Vec3, along: Vec3) {
    face(mesh, points, outward, along);
}

fn quad_split(mesh: &mut Mesh, [a, b, c, d]: [Vec3; 4], outward: Vec3, along: Vec3) {
    face(mesh, [a, b, c], outward, along);
    face(mesh, [a, c, d], outward, along);
}

fn face<const N: usize>(mesh: &mut Mesh, points: [Vec3; N], outward: Vec3, along: Vec3) {
    let Some(mut normal) = (points[1] - points[0])
        .cross(points[2] - points[0])
        .try_normalize()
    else {
        return;
    };
    let reverse = normal.dot(outward) < 0.;
    if reverse {
        normal = -normal;
    }
    let tangent = (along - normal * along.dot(normal)).normalize_or_zero();
    let bitangent = normal.cross(tangent);
    let base = u32::try_from(mesh.vertices.len()).expect("bounded pier mesh");
    mesh.vertices.extend(points);
    mesh.normals.extend([normal; N]);
    mesh.uv
        .extend(points.map(|p| Vec2::new(p.dot(tangent), p.dot(bitangent))));
    for i in 2..u32::try_from(N).expect("triangle or quad") {
        let (b, c) = if reverse { (i, i - 1) } else { (i - 1, i) };
        mesh.triangles.extend([base, base + b, base + c]);
    }
}

fn append_mesh(target: &mut Mesh, source: &Mesh) {
    let base = u32::try_from(target.vertices.len()).expect("bounded pier mesh");
    target.vertices.extend_from_slice(&source.vertices);
    target.normals.extend_from_slice(&source.normals);
    target.uv.extend_from_slice(&source.uv);
    target
        .triangles
        .extend(source.triangles.iter().map(|i| base + i));
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn divisions(length: f32, pitch: f32) -> u16 {
    (length / pitch).ceil().clamp(1., 2048.) as u16
}

fn stations(first: f32, last: f32, pitch: f32) -> impl Iterator<Item = f32> {
    let count = divisions(last - first, pitch);
    (0..=count).map(move |i| {
        if i == count {
            last
        } else {
            (last - first).mul_add(f32::from(i) / f32::from(count), first)
        }
    })
}

#[cfg(test)]
#[path = "mesh_tests.rs"]
mod tests;
