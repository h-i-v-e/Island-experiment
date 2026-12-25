//! Catalogue choices belong to independent, named streams. Adding a new
//! accessory must never advance a shared RNG and redraw the rest of the flag.
use super::{GenerationRequest, Style};

#[derive(Clone, Copy)]
pub(super) struct Seed(pub u64);

impl Seed {
    pub fn branch(self, slot: &str) -> Self {
        let state = slot.bytes().fold(self.0 ^ 0xcbf2_9ce4_8422_2325, |n, b| {
            (n ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
        });
        Self(state).variant(0)
    }

    pub fn variant(self, number: u64) -> Self {
        // SplitMix64 finalizer, using explicit wrapping across debug and release.
        let mut n = self
            .0
            .wrapping_add((number + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
        n = (n ^ (n >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        n = (n ^ (n >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        Self(n ^ (n >> 31))
    }

    pub fn index(self, count: usize) -> usize {
        (self.0 % count as u64) as usize
    }

    pub fn pick<T: Copy>(self, values: &[T]) -> T {
        values[self.index(values.len())]
    }
}

// Ground, light, accent and shadow. The first pair define the country.
// Heraldic highlights use light on accent, linework uses shadow on light.
#[derive(Clone, Copy)]
pub(super) struct Dyes(pub [&'static str; 4]);

const PALETTES: &[Dyes] = &[
    Dyes(["#153757", "#F8CB5F", "#B23439", "#182335"]),
    Dyes(["#A22538", "#FFE9BA", "#244367", "#461D33"]),
    Dyes(["#0C5D55", "#FFF1CD", "#933A39", "#15383C"]),
    Dyes(["#6B294B", "#FFCD62", "#235264", "#35172D"]),
    Dyes(["#23488A", "#FFF5DB", "#B7313D", "#101F3A"]),
    Dyes(["#333043", "#FAE0AF", "#A93832", "#191728"]),
    Dyes(["#254D3B", "#FAD16A", "#982D41", "#18352C"]),
    Dyes(["#983932", "#FFCE65", "#174754", "#481E2B"]),
    Dyes(["#244F69", "#F8EDCF", "#823735", "#162946"]),
    Dyes(["#42316B", "#F6E7BE", "#BA422E", "#261B42"]),
    Dyes(["#A83925", "#FFF4D9", "#46274A", "#511D24"]),
    Dyes(["#146067", "#FCCA57", "#7C2A43", "#123141"]),
    Dyes(["#8B2244", "#FBD074", "#283B6A", "#411834"]),
    Dyes(["#1E3270", "#F7C756", "#822D35", "#171E3A"]),
    Dyes(["#222B34", "#FFB866", "#85333B", "#10171C"]),
    Dyes(["#20595B", "#F5E7CE", "#4B355D", "#152C38"]),
];

pub(super) fn palette(seed: Seed, style: Style) -> Dyes {
    let ink = seed.branch("dyes");
    // Local traditions weight the choices, with some shared colours.
    let preferred: &[usize] = match style {
        Style::Heraldic => &[0, 1, 3, 7, 10, 12],
        Style::Maritime => &[0, 2, 4, 8, 11, 15],
        Style::Celestial => &[0, 3, 5, 9, 13, 14],
        Style::Wild => &[2, 6, 7, 10, 11, 15],
        Style::Auto => &[],
    };
    if preferred.is_empty() || seed.branch("trade").index(3) == 0 {
        ink.pick(PALETTES)
    } else {
        PALETTES[ink.pick(preferred)]
    }
}

pub(super) fn emblem(seed: Seed, style: Style) -> &'static str {
    let pool: &[&str] = match style {
        Style::Heraldic => &[
            "eagle",
            "double-eagle",
            "lion",
            "crown",
            "fleur",
            "shield",
            "rose",
        ],
        Style::Maritime => &[
            "anchor", "compass", "tower", "trident", "ship", "key", "serpent",
        ],
        Style::Celestial => &["sun", "moth", "crescent", "star", "compass"],
        Style::Wild => &["serpent", "moth", "eagle", "rose", "lion", "oak"],
        Style::Auto => crate::motifs::IDS,
    };
    seed.branch("emblem").pick(pool)
}

pub(super) fn name(request: &GenerationRequest) -> String {
    if !request.country.trim().is_empty() {
        return request.country.trim().into();
    }
    let root = Seed(request.seed).branch("name");
    let first = root.branch("root").pick(&[
        "Ash", "Or", "Hav", "Nar", "Sel", "Tor", "Lyr", "Val", "Cor", "Is", "Rov", "Cas", "Dor",
        "Myr", "Bel", "Ven", "Cael", "Eld", "Var", "Sol",
    ]);
    let last = root.branch("ending").pick(&[
        "aine", "enna", "ora", "en", "ael", "mere", "an", "ia", "ess", "haven", "heim", "enport",
        "is", "eth", "oth", "adia", "well", "oss", "ara", "ant",
    ]);
    format!("{first}{last}")
}
