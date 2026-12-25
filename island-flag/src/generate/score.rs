use crate::{Design, Layout, Result, render};

// Compare small blocks rather than full raster buffers. Retain the large
// visible shapes, without letting a subtle outline decide a country's identity.
pub(super) struct Thumbnail {
    blocks: [[u8; 4]; 15 * 9],
    pub quality: u32,
}

impl Thumbnail {
    pub fn new(design: &Design) -> Result<Self> {
        let image = render(design, Layout::Explorer)?.pixmap(90, 50)?;
        let mut blocks = [[0_u16; 4]; 15 * 9];
        let mut total = 0;
        let mut squares = 0;
        let mut visible = 0;
        let mut transitions = 0;
        for (y, row) in image.data().chunks_exact(4 * 90).enumerate() {
            let mut previous = None;
            for (x, pixel) in row.chunks_exact(4).enumerate() {
                let block = &mut blocks[(y / 6) * 15 + x / 6];
                for (sum, channel) in block.iter_mut().zip(pixel) {
                    *sum += u16::from(*channel);
                }
                if pixel[3] < 200 {
                    continue;
                }
                let luma =
                    (3 * u32::from(pixel[0]) + 6 * u32::from(pixel[1]) + u32::from(pixel[2])) / 10;
                total += luma;
                squares += luma * luma;
                visible += 1;
                if previous.is_some_and(|last| luma.abs_diff(last) > 70) {
                    transitions += 1;
                }
                previous = Some(luma);
            }
        }
        let n = visible.max(1);
        let variance = (squares / n).saturating_sub((total / n).pow(2));
        let quality = (variance / 150).min(35).saturating_sub(transitions / 30);
        let mut reduced = [[0; 4]; 15 * 9];
        for (index, block) in blocks.into_iter().enumerate() {
            let count = if index < 15 * 8 { 36 } else { 12 };
            reduced[index] = block.map(|channel| (channel / count) as u8);
        }
        Ok(Self {
            blocks: reduced,
            quality,
        })
    }

    // Approximate 0–1000 scale, counting the visible hoist twice to retain
    // separation even when the fly wraps around the staff.
    pub fn distance(&self, other: &Self) -> u32 {
        let mut sum = 0;
        for (i, (a, b)) in self.blocks.iter().zip(&other.blocks).enumerate() {
            let weight = if i % 15 < 8 { 2 } else { 1 };
            for (a, b) in a.iter().zip(b) {
                sum += weight * u32::from(a.abs_diff(*b));
            }
        }
        sum * 1000 / (23 * 9 * 4 * 255)
    }
}
