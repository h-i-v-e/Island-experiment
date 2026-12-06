//! Repeatable NPC appearances for the twelve authored sailor face shapes.

use crate::rng::Rng;

/// Weights correspond to the Blender keys `Face 01` through `Face 12`.
/// Colours are sRGB bytes, ready for conversion by the renderer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SailorAppearance {
    pub face_weights: [f32; 12],
    pub coat: [u8; 3],
    pub eyes: [u8; 3],
    pub hair: [u8; 3],
}

impl SailorAppearance {
    /// Regenerate the same sailor from a world seed and a persistent NPC identifier.
    #[must_use]
    pub fn generate(world_seed: u64, id: u64) -> Self {
        let identity = Rng::new(world_seed).next_u64() ^ id;
        // Give each trait a separate stream so extending a palette or changing the
        // number of facial samples never changes an unrelated trait.
        let stream = |tag| Rng::new(identity ^ tag);
        Self {
            face_weights: blend_face(stream(0x4661_6365)),
            coat: pick_colour(stream(0x436f_6174), &COATS),
            eyes: pick_colour(stream(0x4579_6573), &EYES),
            hair: pick_colour(stream(0x4861_6972), &HAIR),
        }
    }
}

fn index(rng: &mut Rng, len: usize) -> usize {
    // Bound on the full u64 before converting, including on 32-bit targets.
    usize::try_from(rng.next_u64() % len as u64).expect("index fits in usize")
}

fn blend_face(mut rng: Rng) -> [f32; 12] {
    let mut options = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
    for i in 0..3 {
        let chosen = i + index(&mut rng, options.len() - i);
        options.swap(i, chosen);
    }
    // Keep one recognisable face, with two smaller contributions. Convex
    // weights keep the result within the range sculpted in Blender.
    let main = rng.range(0.58, 0.86);
    let second = (1.0 - main) * rng.range(0.55, 0.82);
    let mut weights = [0.0; 12];
    weights[options[0]] = main;
    weights[options[1]] = second;
    weights[options[2]] = 1.0 - main - second;
    weights
}

// Swatches from the sailor's Blender crew lineup: cloth dyes, irises, and hair.
const COATS: [u32; 8] = [
    0x37_4f_60, 0x59_58_51, 0x68_50_41, 0x54_62_5d, 0x62_51_5a, 0x33_45_54, 0x58_6a_73, 0x70_4e_48,
];
const EYES: [u32; 7] = [
    0x71_66_47, 0x54_6b_71, 0x4f_42_37, 0x71_80_6c, 0x73_60_44, 0x49_59_62, 0x68_51_44,
];
const HAIR: [u32; 8] = [
    0x42_32_2b, 0x58_41_2d, 0x77_66_4d, 0x34_2f_2c, 0x82_69_54, 0x51_41_39, 0x67_50_48, 0x6d_67_60,
];

fn pick_colour(mut rng: Rng, swatches: &[u32]) -> [u8; 3] {
    let a = swatches[index(&mut rng, swatches.len())].to_be_bytes();
    let b = swatches[index(&mut rng, swatches.len())].to_be_bytes();
    let tint = u16::from(rng.next_u64().to_le_bytes()[0] / 4);
    [1, 2, 3].map(|c| {
        let value = (u16::from(a[c]) * (255 - tint) + u16::from(b[c]) * tint + 127) / 255;
        u8::try_from(value).expect("a mixture of two bytes fits in a byte")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_sailor_has_a_stable_appearance() {
        let sailor = SailorAppearance::generate(2098, 1);
        assert_eq!(sailor.coat, [103, 80, 68]);
        assert_eq!(sailor.eyes, [115, 96, 68]);
        assert_eq!(sailor.hair, [110, 86, 75]);
        for (face, expected) in [(5, 0.074_578), (10, 0.123_398), (11, 0.802_024)] {
            assert!((sailor.face_weights[face] - expected).abs() < 1e-6);
        }
    }

    #[test]
    fn identities_reproduce_independently_of_spawn_order() {
        let crew: Vec<_> = (0..128)
            .map(|id| SailorAppearance::generate(2098, id))
            .collect();
        for (index, original) in crew.iter().enumerate().rev() {
            let id = index as u64;
            assert_eq!(*original, SailorAppearance::generate(2098, id));
            assert_ne!(*original, SailorAppearance::generate(2099, id));
            let weights = original.face_weights;
            assert_eq!(weights.iter().filter(|&&w| w > 0.0).count(), 3);
            assert!((weights.iter().sum::<f32>() - 1.0).abs() < 1e-6);
            assert!(weights.iter().all(|w| (0.0..=1.0).contains(w)));
        }
        for (i, appearance) in crew.iter().enumerate() {
            assert!(!crew[..i].contains(appearance));
        }
    }
}
