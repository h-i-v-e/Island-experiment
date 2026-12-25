//! A narrow masonry span from the unoccupied side of the apron to a detached wall.

use super::{BERTH_OFFSET, HarbourFrame, wall};
use crate::{Mesh, Vec2, Vec3, piers::quay};

const SPAN: f32 = 5.;
const SLAB: f32 = 0.46;

pub(super) struct Footbridge {
    pub(super) apron: [Vec3; 2],
    pub(super) landing: [Vec3; 2],
}

impl Footbridge {
    pub(super) fn new(frame: HarbourFrame, landing: [Vec3; 2]) -> Self {
        let apron = quay::BRIDGE_ACROSS.map(|offset| {
            frame
                .point(-BERTH_OFFSET - offset, quay::FRONT)
                .extend(landing[0].z)
        });
        Self { apron, landing }
    }

    pub(super) fn append_navigation(&self, mesh: &mut Mesh) {
        // The pier and harbour use different origins. Share exact vertices
        // even if world-space conversion differed by a fraction of a mm.
        let seam = self.apron.map(|edge| {
            mesh.vertices
                .iter()
                .copied()
                .find(|point| point.distance_squared(edge) < 1e-6)
                .unwrap_or(edge)
        });
        wall::walk_strip(mesh, seam, self.landing);
    }

    pub(super) fn build(
        &self,
        sample: &impl Fn(Vec2) -> Option<f32>,
        mesh: &mut Mesh,
    ) -> Option<()> {
        let [near_left, near_right] = self.apron;
        let [far_left, far_right] = self.landing;
        let soffit = near_left.z - SLAB;
        block(mesh, [near_left, near_right, far_right, far_left], soffit);

        // Interpolate both sides so even a skew landing has its supports
        // wholly under the deck. Embed the feet below the lowest corner.
        let length = near_left
            .midpoint(near_right)
            .distance(far_left.midpoint(far_right));
        let spans = (length / SPAN).ceil();
        let edge = |fraction| {
            let left = near_left.lerp(far_left, fraction);
            let right = near_right.lerp(far_right, fraction);
            [left.lerp(right, 0.13), left.lerp(right, 0.87)]
        };
        let mut span = 1.;
        while span < spans {
            let front = edge(span / spans - 0.45 / length);
            let back = edge(span / spans + 0.45 / length);
            let cap = [front[0], front[1], back[1], back[0]].map(|v| v.with_z(soffit + 0.06));
            let bottom = cap.iter().try_fold(soffit, |low, v| {
                let z = sample(v.truncate())?;
                z.is_finite().then_some(low.min(z))
            })?;
            block(mesh, cap, bottom - 0.55);
            span += 1.;
        }
        Some(())
    }
}

fn block(mesh: &mut Mesh, top: [Vec3; 4], base: f32) {
    let bottom = top.map(|v| v.with_z(base));
    for indices in [[0, 1, 2], [0, 2, 3]] {
        for (ring, outward) in [(top, Vec3::Z), (bottom, Vec3::NEG_Z)] {
            let points = indices.map(|i| ring[i]);
            wall::triangle(mesh, points, points.map(Vec3::truncate), outward);
        }
    }
    let centre = (top[0] + top[1] + top[2] + top[3]) * 0.25;
    for i in 0..4 {
        let j = (i + 1) % 4;
        let direction = (top[j] - top[i]).normalize();
        let outward = top[i].midpoint(top[j]) - centre;
        for face in [[top[i], top[j], bottom[j]], [top[i], bottom[j], bottom[i]]] {
            let uv = face.map(|v| Vec2::new(v.dot(direction), v.z));
            wall::triangle(mesh, face, uv, outward);
        }
    }
}
