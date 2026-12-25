use std::collections::BTreeSet;

use super::{
    Style, arrange,
    identity::{self, Seed},
};
use crate::{
    CrossKind, Design, Direction, FlagError, Layer, Layout, Result, Shape, motifs, render,
};

/// Preserve the editable structure, imported artwork, placement and locks.
/// A locked layer protects linked colours too, even those used by siblings.
pub fn shuffle(design: &Design, seed: u64) -> Result<Design> {
    let original = render(design, Layout::Explorer)?;
    let mut fixed: BTreeSet<_> = design.locked_colors.iter().map(String::as_str).collect();
    protect(&design.layers, false, &mut fixed);

    // The caller retains its draft for undo, so the returned draft must own
    // its layers and embedded illustrations independently.
    let mut result = design.clone();
    let root = Seed(seed).branch("shuffle-v1");
    result.seed = seed;
    let swatches = arrange::swatches(identity::palette(root, Style::Auto));
    for (slot, color) in &mut result.palette {
        if fixed.contains(slot.as_str()) {
            continue;
        }
        let dye = swatches.get(slot).unwrap_or_else(|| {
            let fallback = root
                .branch(slot)
                .pick(&["ground", "light", "accent", "shadow", "linen"]);
            &swatches[fallback]
        });
        color.clone_from(dye);
    }
    randomise(&mut result.layers, root);
    edge_plain_field(&mut result.layers, root);
    if render(&result, Layout::Explorer)?.as_str() == original.as_str() {
        return Err(FlagError::Invalid(
            "Nothing changed. Try a different seed or unlock a layer or palette colour.".into(),
        ));
    }
    Ok(result)
}

// With the colours and the device locked, a pair of narrow hems still gives
// a plain ensign a meaningful variation without painting over the device.
fn edge_plain_field(layers: &mut [Layer], seed: Seed) {
    let Some((field, devices)) = layers.split_first_mut() else {
        return;
    };
    if field.locked
        || !field.visible
        || !matches!(field.shape, Shape::Field)
        || devices.is_empty()
        || !devices
            .iter()
            .all(|l| matches!(l.shape, Shape::Motif { .. }))
    {
        return;
    }
    let direction = seed
        .branch("trim")
        .pick(&[Direction::Horizontal, Direction::Vertical]);
    let axis = |l: &Layer| {
        if direction == Direction::Horizontal {
            (l.y, l.h)
        } else {
            (l.x, l.w)
        }
    };
    let overlaps_hem = devices.iter().any(|l| {
        let (centre, length) = axis(l);
        centre.min(1.0 - centre) - length * 0.5 < 0.06
    });
    if overlaps_hem {
        return;
    }
    field.shape = Shape::Bands {
        direction,
        weights: vec![1, 16, 1],
    };
    field.paints = vec![devices[0].paints[0].clone(), field.paints[0].clone()];
}

fn protect<'a>(layers: &'a [Layer], inherited: bool, fixed: &mut BTreeSet<&'a str>) {
    for layer in layers {
        let locked = layer.locked || inherited;
        if locked {
            fixed.extend(layer.paints.iter().map(String::as_str));
            if let Shape::Vector { paint_map, .. } = &layer.shape {
                fixed.extend(paint_map.values().map(String::as_str));
            }
        }
        if let Shape::Group { layers, .. } = &layer.shape {
            protect(layers, locked, fixed);
        }
    }
}

fn randomise(layers: &mut [Layer], root: Seed) {
    let has_device = layers.iter().any(|layer| {
        matches!(
            layer.shape,
            Shape::Motif { .. } | Shape::Vector { .. } | Shape::Group { .. }
        )
    });
    for layer in layers
        .iter_mut()
        .filter(|item| !item.locked && item.visible)
    {
        let seed = root.branch(&layer.id);
        match &mut layer.shape {
            Shape::Motif { .. } if matches!(layer.id.as_str(), "hoist-star" | "fly-star") => {
                // Matched flanking symbols are too small to carry elaborate arms.
                let ornament = root.branch("flank");
                let mark = ornament.pick(&["star", "fleur", "sun"]);
                layer.shape = arrange::motif(mark, ornament, 45);
            }
            Shape::Motif { motif, .. } => {
                let names = motifs::IDS;
                let index = names.iter().position(|name| name == motif).unwrap_or(0);
                let next = names[(index + 1 + seed.index(names.len() - 1)) % names.len()];
                layer.shape = arrange::motif(next, seed.branch("parts"), 60);
            }
            Shape::Cross {
                variant, thickness, ..
            } => {
                *variant =
                    seed.pick(&[CrossKind::Upright, CrossKind::Saltire, CrossKind::Burgundy]);
                *thickness = seed.branch("width").pick(&[0.11, 0.14, 0.18, 0.21]);
            }
            Shape::Bands { weights, .. } if has_device => {
                // Keep the panel beneath a placed charge. Turning a horizontal
                // stripe through 90° can make half the emblem disappear.
                let sum: u32 = weights.iter().copied().map(u32::from).sum();
                for (index, weight) in weights.iter_mut().enumerate() {
                    let factor = seed.variant(index as u64).pick(&[950, 975, 1025, 1050]);
                    *weight = ((u32::from(*weight) * factor + sum / 2) / sum).max(1) as u16;
                }
            }
            Shape::Bands { direction, weights } => {
                *direction = seed.pick(&[
                    Direction::Horizontal,
                    Direction::Vertical,
                    Direction::Diagonal,
                    Direction::Reverse,
                ]);
                if weights.len() % 2 == 1 {
                    let middle = weights.len() / 2;
                    weights[middle] = seed.branch("width").pick(&[1, 2, 3, 4]);
                }
            }
            Shape::Check {
                columns,
                rows,
                diamond,
            } => {
                (*columns, *rows) = seed.pick(&[(2, 2), (4, 3), (6, 4), (8, 5)]);
                *diamond = seed.branch("shape").index(2) == 0;
            }
            Shape::Group { layers, .. } => randomise(layers, seed),
            Shape::Field | Shape::Disc | Shape::Vector { .. } => {}
        }
    }
}
