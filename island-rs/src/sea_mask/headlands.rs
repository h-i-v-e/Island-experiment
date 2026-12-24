//! Estimate the share of the horizon blocked by land. Sweep parallel lines
//! instead of casting a fan of rays from every sea texel.
use super::{ISLAND_WORLD_METRES, quantize};
use rayon::prelude::*;

const GRID_LIMIT: usize = 192;
const DIRECTIONS_PER_QUADRANT: usize = 12;

pub(super) fn apply(rgba: &mut [u8], width: usize, height: usize) {
    let _timer = crate::profiling::StageTimer::new("sea_mask.headlands");
    let side = GRID_LIMIT.min(width).min(height);

    // Sample the existing bake at cell centres. Saturated red and zero
    // shore distance also include the last two centimetres of swash.
    let mut land = vec![false; side * side];
    for (i, dry) in land.iter_mut().enumerate() {
        let x = (2 * (i % side) + 1) * width / (2 * side);
        let y = (2 * (i / side) + 1) * height / (2 * side);
        let offset = 4 * (y * width + x);
        *dry = rgba[offset] == 255 && rgba[offset + 1] == 0;
    }
    if !land.contains(&true) || !land.contains(&false) {
        return;
    }

    let shelter = enclosure(&land, side);
    if !shelter.iter().any(|&value| value > 0.0) {
        return;
    }

    let columns: Vec<_> = (0..width).map(|x| axis(x, width, side)).collect();
    rgba.par_chunks_exact_mut(width * 4)
        .enumerate()
        .for_each(|(y, row)| {
            let (a, b, t) = axis(y, height, side);
            let top = &shelter[a * side..];
            let bottom = &shelter[b * side..];
            for (pixel, &(left, right, s)) in row.chunks_exact_mut(4).zip(&columns) {
                if pixel[0] == 255 || pixel[2] == 255 {
                    continue;
                }
                let first = top[left] + (top[right] - top[left]) * s;
                let last = bottom[left] + (bottom[right] - bottom[left]) * s;
                pixel[2] = pixel[2].max(quantize(first + (last - first) * t));
            }
        });
}

fn axis(index: usize, length: usize, side: usize) -> (usize, usize, f32) {
    let coordinate = ((index as f32 + 0.5) * side as f32 / length as f32 - 0.5).max(0.);
    let base = coordinate as usize;
    (base, (base + 1).min(side - 1), coordinate - base as f32)
}

fn enclosure(land: &[bool], side: usize) -> Vec<f32> {
    let mut blocked = vec![0.; land.len()];
    let mut weights = vec![0.; side + 1];
    for direction in 0..DIRECTIONS_PER_QUADRANT {
        let turn = (direction as f32 + 0.5) / DIRECTIONS_PER_QUADRANT as f32 - 0.5;
        let angle = turn * std::f32::consts::FRAC_PI_2;
        let step_metres = ISLAND_WORLD_METRES / (side as f32 * angle.cos());
        // Nearby headlands count fully. Give distant land less weight
        // as a longer stretch of open water lets swell build up again.
        for (steps, weight) in weights.iter_mut().enumerate() {
            *weight = smooth_unit((1400. - steps as f32 * step_metres) / 900.);
        }
        for strides in [(1, side), (side, 1)] {
            sweep(land, &mut blocked, side, angle.tan(), &weights, strides);
        }
    }

    // A straight beach already blocks half the horizon. Only the extra
    // enclosure shelters the bay, with a little motion even in a lagoon.
    for value in &mut blocked {
        let fraction = *value / (4 * DIRECTIONS_PER_QUADRANT) as f32;
        *value = 0.90 * smooth_unit((fraction - 0.5) / 0.4);
    }
    smooth_water(&blocked, land, side)
}

// Scan both ends of each line. Transposing the strides rotates the scan by
// a quarter turn. Each intercept starts open until the first actual land hit.
fn sweep(
    land: &[bool],
    blocked: &mut [f32],
    side: usize,
    slope: f32,
    weights: &[f32],
    (across, down): (usize, usize),
) {
    for reverse in [false, true] {
        let mut last_land = [0; 3 * GRID_LIMIT];
        for step in 0..side {
            let y = if reverse { side - 1 - step } else { step };
            // |slope| <= 1, so biasing each intercept by one tile keeps it positive.
            let start = (side as f32 - y as f32 * slope).round() as usize;
            for (x, last) in last_land[start..start + side].iter_mut().enumerate() {
                let i = y * down + x * across;
                if land[i] {
                    *last = step + 1;
                } else if *last != 0 {
                    blocked[i] += weights[step + 1 - *last];
                }
            }
        }
    }
}

fn smooth_unit(x: f32) -> f32 {
    let t = x.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

// Average water only so bilinear filtering does not reintroduce waves at the shore.
fn smooth_water(blocked: &[f32], land: &[bool], side: usize) -> Vec<f32> {
    let mut smoothed = vec![0.; blocked.len()];
    for (i, value) in smoothed.iter_mut().enumerate() {
        let (x, y) = (i % side, i / side);
        let mut count = 0;
        for v in y.saturating_sub(1)..=(y + 1).min(side - 1) {
            for u in x.saturating_sub(1)..=(x + 1).min(side - 1) {
                let j = v * side + u;
                if !land[j] {
                    *value += blocked[j];
                    count += 1;
                }
            }
        }
        *value /= count.max(1) as f32;
    }
    smoothed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn coast(width: usize, height: usize, land: impl Fn(f32, f32) -> bool) -> Vec<u8> {
        let mut rgba = vec![0; width * height * 4];
        for (i, pixel) in rgba.chunks_exact_mut(4).enumerate() {
            let x = (i % width) as f32 / width as f32;
            let y = (i / width) as f32 / height as f32;
            let colour = if land(x, y) {
                [255, 0, 0, 255]
            } else {
                [0, 128, 0, 255]
            };
            pixel.copy_from_slice(&colour);
        }
        rgba
    }

    fn bay(x: f32, y: f32) -> bool {
        y >= 0.76 || (y >= 0.38 && (x - 0.5).abs() > 0.10)
    }

    #[test]
    fn sheltered_water_has_residual_motion_and_opens_up_towards_the_mouth() {
        for side in [64, 256, 512] {
            let mut rgba = coast(side, side, bay);
            apply(&mut rgba, side, side);
            let blue = |y| rgba[4 * (y * side + side / 2) + 2];
            let samples = [0.71, 0.60, 0.50, 0.42, 0.38, 0.32, 0.10]
                .map(|y| blue((y * side as f32) as usize));
            assert!((155..=231).contains(&samples[0]), "{samples:?}");
            assert!(samples.windows(2).all(|w| w[0] >= w[1]), "{samples:?}");
            assert_eq!(samples[6], 0);
            assert!((1..samples[0]).contains(&samples[2]));
        }
    }

    #[test]
    fn an_open_coast_and_tile_boundaries_do_not_block_the_swell() {
        for (width, height) in [(1, 1), (16, 16), (256, 128), (512, 512)] {
            for slope in [0., 1.] {
                let mut rgba = coast(width, height, |x, y| y >= 0.5 + slope * (x - 0.5));
                apply(&mut rgba, width, height);
                assert!(rgba.chunks_exact(4).all(|pixel| pixel[2] == 0));
            }
        }
    }

    #[test]
    fn headlands_preserve_land_river_suppression_and_the_exterior_wall_guide() {
        let mut rgba = coast(192, 192, bay);
        let river = 4 * (120 * 192 + 96);
        let wall = river + 4;
        rgba[river + 2] = 245;
        rgba[wall + 3] = 26;
        apply(&mut rgba, 192, 192);
        assert_eq!(&rgba[river..river + 4], &[0, 128, 245, 255]);
        assert!(rgba[wall + 2] > 100);
        assert_eq!(rgba[wall + 3], 26);
        assert!(
            rgba.chunks_exact(4)
                .filter(|pixel| pixel[0] == 255)
                .all(|pixel| pixel == [255, 0, 0, 255])
        );
    }

    #[test]
    #[ignore = "manual timing of the extra work at the game's sea-mask resolution"]
    fn time_headland_shelter() {
        let mut rgba = coast(2048, 2048, bay);
        for _ in 0..6 {
            let start = std::time::Instant::now();
            apply(&mut rgba, 2048, 2048);
            eprintln!("2048x2048 headland shelter: {:?}", start.elapsed());
            std::hint::black_box(&rgba);
        }
    }
}
