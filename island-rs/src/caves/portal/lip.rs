use super::{Portal, PortalProfile, Vertex, field};
use crate::{ISLAND_WORLD_METRES, Vec3};

impl Portal {
    /// Build the cubic and its weathering offset once for every sampled strip.
    pub(super) fn lip_curve(&self, source: Vertex, target: Vertex) -> impl Fn(f32) -> Vertex {
        let delta = target.p - source.p;
        let axis = self.inward.extend(0.0);
        let above_sill = ((target.p.z - self.origin.z) / 0.9).clamp(0.0, 1.0);
        let wall = above_sill * above_sill * (3.0 - 2.0 * above_sill);
        let projected = |v: Vec3| v - source.n * v.dot(source.n);
        let control_a = if self.profile == PortalProfile::Weathered {
            // Neighbouring floor and jamb strips can converge to the same
            // throat corner. Give them identical horizontal progress at grade
            // so neither can fold back over the other.
            let guide = projected(delta - axis * delta.dot(axis) * wall);
            let rise = (source.p.z - self.origin.z)
                .abs()
                .max((target.p.z - self.origin.z).abs());
            let at_face = (rise / 0.35).clamp(0.0, 1.0);
            let mut handle = delta.truncate().extend(0.0).lerp(guide, at_face) * 0.65;
            handle.z = handle.z.clamp(delta.z.min(0.0), delta.z.max(0.0));
            handle
        } else {
            projected(delta) * 0.65
        };
        // Keep the second exterior control point near the cliff. Advancing it
        // most of the tunnel depth immediately after a short vertical handle
        // made the crown bend through almost 90 degrees in just centimetres.
        // The longer final handle lets the lip round first, then enter the tunnel.
        let end_handle = if self.is_exterior() { 0.95 } else { 0.4 };
        let control_b = delta - axis * delta.dot(axis) * end_handle;
        // Broad weathering pockets fade with zero slope at both joins. The
        // floor mask keeps the sill and walking surface free of displacement.
        let erosion = if self.profile == PortalProfile::Weathered {
            let grain = field::noise3(0x524f_434b, target.p * 0.84);
            -target.n * ((0.23 + 0.22 * grain) * above_sill * above_sill)
        } else {
            Vec3::ZERO
        };
        let exterior = self.is_exterior();
        move |t| {
            if t <= 0.0 {
                return source;
            }
            if t >= 1.0 {
                return target;
            }
            let u = 1.0 - t;
            let p = source.p
                + control_a * (3.0 * u * u * t)
                + control_b * (3.0 * u * t * t)
                + delta * t.powi(3);
            let p = p + erosion * (16.0 * t * t * u * u);
            let blended_normal = source.n.lerp(target.n, t * t * (3.0 - 2.0 * t));
            let normal = if exterior {
                // Lighting must follow the cubic's bend. Merely blending endpoint
                // normals leaves them pointing into the curved surface near the rim,
                // producing a sharp shadow terminator despite the rounded geometry.
                let along = (control_a * (3.0 * u * u)
                    + (control_b - control_a) * (6.0 * u * t)
                    + (delta - control_b) * (3.0 * t * t)
                    + erosion * (32.0 * t * u * (1.0 - 2.0 * t)))
                    .normalize_or_zero();
                (blended_normal - along * blended_normal.dot(along)).normalize_or_zero()
            } else {
                blended_normal.normalize_or_zero()
            };
            Vertex {
                p,
                n: normal,
                uv: p.truncate() / ISLAND_WORLD_METRES,
            }
        }
    }
}
