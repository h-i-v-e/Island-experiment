//! One opaque draw at distance. Deeply padded colour strips retain the stone,
//! dark iron, openings and verdigris silhouettes even with coarse mip levels.
use super::{Builder, BuildingLod, BuildingRecipe, Slot};
use crate::BakedAtlas;

const SLOTS: [Slot; 5] = [
    Slot::Wall,
    Slot::Trim,
    Slot::Roof,
    Slot::Interior,
    Slot::Door,
];

pub(super) fn merge(mut lod: BuildingLod) -> BuildingLod {
    for part in &mut lod.parts {
        if part.material != Slot::Glass {
            let chart = SLOTS
                .iter()
                .position(|s| *s == part.material)
                .expect("tower chart");
            let u = (f32::from(u8::try_from(chart).unwrap()) + 0.5)
                / f32::from(u8::try_from(SLOTS.len()).unwrap());
            part.mesh.uvs.fill([u, 0.5]);
            part.material = Slot::Atlas;
        }
    }
    let mut merged = Builder::default();
    merged.append(lod, 0.);
    merged.finish()
}

pub(super) fn bake(r: &BuildingRecipe) -> BakedAtlas {
    let size = r.atlas_size as usize;
    let mut row = Vec::with_capacity(size * 4);
    let colours = SLOTS.map(|slot| {
        let [red, green, blue, _] = crate::materials::colour(r, slot);
        crate::bake::rgba([red, green, blue])
    });
    for x in 0..size {
        row.extend_from_slice(&colours[x * colours.len() / size]);
    }
    BakedAtlas {
        size: r.atlas_size,
        albedo: row.repeat(size),
        normal: [128, 128, 255, 255].repeat(size * size),
        masks: [255, 195, 0, 255].repeat(size * size),
    }
}
