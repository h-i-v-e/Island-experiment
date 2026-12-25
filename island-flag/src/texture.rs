use crate::{FlagError, RenderedSvg, Result};
use resvg::{
    tiny_skia::{Pixmap, Transform},
    usvg,
};

const MAX_SIDE: u32 = 4096;
const SURFACE_BUDGET: u64 = 384 * 1024 * 1024;

// Isolated groups need an offscreen surface while their children render.
// Siblings share the same budget. A clip is applied after its children finish.
fn group_surfaces(group: &usvg::Group) -> u64 {
    let children = group.children().iter().filter_map(|child| match child {
        usvg::Node::Group(inner) => Some(group_surfaces(inner)),
        _ => None,
    });
    let clip = group.clip_path().map_or(0, clip_surfaces);
    u64::from(group.should_isolate()) + clip.max(children.max().unwrap_or(0))
}

fn clip_surfaces(clip: &usvg::ClipPath) -> u64 {
    let nested = clip.clip_path().map_or(0, clip_surfaces);
    1 + nested.max(group_surfaces(clip.root()))
}

pub(crate) fn check_surfaces(tree: &usvg::Tree, width: u32, height: u32) -> Result<()> {
    // Count full-size surfaces, plus the destination and room for a mask.
    let estimate = 4 * u64::from(width) * u64::from(height) * (2 + group_surfaces(tree.root()));
    if estimate > SURFACE_BUDGET {
        return Err(FlagError::Invalid(
            "Too many overlapping clip or opacity groups for this texture size. Simplify the artwork or reduce the width.".into(),
        ));
    }
    Ok(())
}

impl RenderedSvg {
    /// Rasterise at explicit dimensions for scoring and inspection.
    /// The returned pixels are premultiplied, unlike the PNG output.
    pub fn pixmap(&self, width: u32, height: u32) -> Result<Pixmap> {
        if !(1..=MAX_SIDE).contains(&width) || !(1..=MAX_SIDE).contains(&height) {
            return Err(FlagError::Invalid(
                "Texture dimensions must be 1–4096".into(),
            ));
        }
        let resolvers = usvg::Resolvers {
            image_href: usvg::ImageHrefResolver {
                resolve_data: Box::new(|_, _, _, _| None),
                resolve_string: Box::new(|_, _, _| None),
            },
        };
        let tree = usvg::Tree::from_str(self.as_str(), &usvg::Options::default(), &resolvers)
            .map_err(|e| FlagError::Invalid(format!("Cannot render SVG: {e}")))?;
        check_surfaces(&tree, width, height)?;
        let size = tree.size();
        let transform =
            Transform::from_scale(width as f32 / size.width(), height as f32 / size.height());
        let mut image = Pixmap::new(width, height)
            .ok_or_else(|| FlagError::Invalid("Texture allocation failed".into()))?;
        resvg::render(&tree, transform, &mut image.as_mut());
        Ok(image)
    }

    /// Render at the requested width, preserving the aspect ratio. Portrait
    /// designs are scaled down if their height would exceed the texture limit.
    pub fn png(&self, width: u32) -> Result<Vec<u8>> {
        if !(1..=MAX_SIDE).contains(&width) {
            return Err(FlagError::Invalid("Texture width must be 1–4096".into()));
        }
        let height = (f64::from(width) / self.ratio).round().max(1.) as u32;
        let (width, height) = if height > MAX_SIDE {
            ((f64::from(MAX_SIDE) * self.ratio).round() as u32, MAX_SIDE)
        } else {
            (width, height)
        };
        encode(self.pixmap(width, height)?)
    }
}

fn encode(image: Pixmap) -> Result<Vec<u8>> {
    let (width, height) = (image.width(), image.height());
    let opaque = image.pixels().iter().all(|p| p.alpha() == 255);
    let mut data = if opaque {
        image.take()
    } else {
        image.take_demultiplied()
    };
    let color = if opaque {
        // Compact the RGB channels in place for opaque cloth.
        for i in 0..(width * height) as usize {
            data.copy_within(i * 4..i * 4 + 3, i * 3);
        }
        data.truncate((width * height * 3) as usize);
        png::ColorType::Rgb
    } else {
        bleed(&mut data, width as usize);
        png::ColorType::Rgba
    };
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_color(color);
    encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(&data)?;
    writer.finish()?;
    Ok(bytes)
}

// Fill the RGB of transparent edge texels from a visible neighbour. Keep the
// original alpha so bilinear sampling at a fork doesn't add a black outline.
fn bleed(data: &mut [u8], width: usize) {
    let stride = width * 4;
    for i in (0..data.len()).step_by(4) {
        if data[i + 3] != 0 {
            continue;
        }
        let mut neighbor = |j: usize| {
            if data[j + 3] == 0 {
                return false;
            }
            data.copy_within(j..j + 3, i);
            true
        };
        if (i % stride != 0 && neighbor(i - 4))
            || ((i + 4) % stride != 0 && neighbor(i + 4))
            || (i >= stride && neighbor(i - stride))
        {
            continue;
        }
        if i + stride < data.len() {
            data.copy_within(i + stride..i + stride + 3, i);
        }
    }
}
