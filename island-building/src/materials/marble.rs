//! Seamless, gently folded mineral veins in honed ivory marble.
use crate::{MaterialSlot, MaterialTexture};
use std::f32::consts::TAU;

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
pub(super) fn texture(atlas_size: u32, seed: u64) -> MaterialTexture {
    let size = atlas_size.clamp(128, 512);
    let count = (size * size) as usize;
    let mut albedo = Vec::with_capacity(count * 4);
    let mut masks = Vec::with_capacity(count * 4);
    let phase = f32::from((seed % 997) as u16) * TAU / 997.;
    for y in 0..size {
        for x in 0..size {
            let u = (x as f32 + 0.5) * TAU / size as f32;
            let v = (y as f32 + 0.5) * TAU / size as f32;
            let fold = 1.10 * (u + v + phase).sin()
                + 0.44 * (2. * u - v).cos()
                + 0.21 * (4. * u + 3. * v).sin()
                + 0.078 * (9. * v - 4. * u).sin()
                + 0.031 * (17. * u + 7. * v + phase).cos();
            let band = u - 2. * v + fold + phase;
            let seam = (-15. * band.sin().abs()).exp();
            let hairline = (-32. * (band + 0.23 + 0.22 * (2. * u + v).cos()).sin().abs()).exp();
            let cloud = 4.0 * (band + fold).cos() + 2.1 * (3. * u + v + fold).sin();
            let shade = cloud - (23. + 12. * (u + 2. * v).sin()) * seam - 14. * hairline;
            albedo.extend([
                (232. + shade) as u8,
                (229. + shade * 0.94) as u8,
                (221. + shade * 0.77) as u8,
                255,
            ]);
            masks.extend([255, (72. + 12. * seam) as u8, 0, 255]);
        }
    }
    MaterialTexture {
        slot: MaterialSlot::Marble,
        size,
        source_hash: super::hash_bytes(&albedo),
        albedo,
        masks,
        normal: [128, 128, 255, 255].repeat(count),
        physical_size: [2.; 2],
    }
}
