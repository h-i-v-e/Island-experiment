//! Original vector charges. Every drawing uses a 200-unit square centred on the
//! origin. Fragments are independent, so a flag can repeat a device without ID
//! collisions or a shared stylesheet. Named groups remain editable on export.

use crate::{FlagError, Result};
use std::{collections::BTreeMap, fmt::Write};

mod beasts;
mod eagle;
mod regalia;
mod symbols;

pub const IDS: &[&str] = &[
    "eagle",
    "double-eagle",
    "lion",
    "moth",
    "serpent",
    "sun",
    "star",
    "crescent",
    "compass",
    "fleur",
    "rose",
    "oak",
    "anchor",
    "ship",
    "trident",
    "tower",
    "key",
    "crown",
    "shield",
];

type Choices = &'static [(&'static str, &'static [&'static str])];
type Parts = BTreeMap<String, String>;

/// Ordered slots and their allowed values. The first choice is the default.
pub fn options(id: &str) -> Choices {
    match id {
        "eagle" | "double-eagle" => &[
            ("crown", &["royal", "ducal", "none"]),
            ("wings", &["spread", "raised", "swept"]),
            (
                "shield",
                &["anchor", "star", "cross", "fleur", "plain", "none"],
            ),
            ("left-claw", &["empty", "sword", "orb", "sceptre"]),
            ("right-claw", &["empty", "sword", "orb", "sceptre"]),
        ],
        "shield" => &[("charge", &["cross", "anchor", "star", "fleur", "plain"])],
        "crown" => &[("style", &["royal", "ducal"])],
        "star" => &[("points", &["5", "4", "6", "8"])],
        "sun" => &[("rays", &["flaming", "straight", "none"])],
        "crescent" => &[("companion", &["star", "none", "sun"])],
        "tower" => &[("pennant", &["flying", "none"])],
        "ship" => &[("sail", &["plain", "cross", "star"])],
        "lion" => &[("crown", &["none", "ducal"])],
        _ => &[],
    }
}

/// Render a device with silhouette, accent, highlight and detail paints, in that order.
/// The caller supplies CSS hexadecimal colours. Parts only select authored artwork.
pub fn draw(id: &str, colors: &[&str; 4], parts: &Parts) -> Result<String> {
    if !IDS.contains(&id) {
        return Err(FlagError::Invalid(format!("Unknown motif '{id}'")));
    }
    for color in colors {
        if !matches!(color.len(), 4 | 5 | 7 | 9)
            || !color.starts_with('#')
            || !color.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
        {
            return Err(FlagError::Invalid(format!("Invalid colour for '{id}'")));
        }
    }
    let slots = options(id);
    for (key, value) in parts {
        if !slots
            .iter()
            .any(|(k, choices)| key == k && choices.contains(&value.as_str()))
        {
            return Err(FlagError::Invalid(format!(
                "Unknown option '{key}={value}' for '{id}'"
            )));
        }
    }

    let mut art = Artwork {
        svg: String::with_capacity(640),
        colors: *colors,
    };
    let choice = |key: &str| {
        let default = slots
            .iter()
            .find(|(name, _)| *name == key)
            .expect("declared slot")
            .1[0];
        parts.get(key).map_or(default, String::as_str)
    };
    art.group(id, "", |art| match id {
        "eagle" | "double-eagle" => eagle::draw(art, id == "double-eagle", &choice),
        "lion" => beasts::lion(art, choice("crown")),
        "moth" => beasts::moth(art),
        "serpent" => beasts::serpent(art),
        "sun" => symbols::sun(art, choice("rays")),
        "star" => symbols::star(art, choice("points")),
        "crescent" => symbols::crescent(art, choice("companion")),
        "compass" => symbols::compass(art),
        "fleur" => symbols::fleur(art),
        "rose" => symbols::rose(art),
        "oak" => symbols::oak(art),
        "anchor" => regalia::anchor(art),
        "ship" => regalia::ship(art, choice("sail")),
        "trident" => regalia::trident(art),
        "tower" => regalia::tower(art, choice("pennant")),
        "key" => regalia::key(art),
        "crown" => regalia::crown(art, choice("style")),
        "shield" => regalia::shield(art, choice("charge")),
        _ => unreachable!("registered motifs have a drawing"),
    });
    Ok(art.svg)
}

struct Artwork<'a> {
    svg: String,
    colors: [&'a str; 4],
}

impl<'a> Artwork<'a> {
    fn group(&mut self, label: &str, transform: &str, paint: impl FnOnce(&mut Self)) {
        write!(self.svg, r#"<g data-part="{label}""#).unwrap();
        if !transform.is_empty() {
            write!(self.svg, r#" transform="{transform}""#).unwrap();
        }
        self.svg.push('>');
        paint(self);
        self.svg.push_str("</g>");
    }

    fn mirrored(&mut self, paint: impl Fn(&mut Self)) {
        self.group("left", "", &paint);
        self.group("right", "scale(-1 1)", &paint);
    }

    fn path(&mut self, color: &str, d: &str) {
        write!(
            self.svg,
            r#"<path fill="{color}" fill-rule="evenodd" d="{d}"/>"#
        )
        .unwrap();
    }

    fn line(&mut self, color: &str, width: u8, d: &str) {
        write!(self.svg,
            r#"<path fill="none" stroke="{color}" stroke-width="{width}" stroke-linecap="round" stroke-linejoin="round" d="{d}"/>"#).unwrap();
    }

    fn circle(&mut self, color: &str, x: i16, y: i16, radius: u8) {
        write!(
            self.svg,
            r#"<circle fill="{color}" cx="{x}" cy="{y}" r="{radius}"/>"#
        )
        .unwrap();
    }

    fn recolor(&mut self, colors: [&'a str; 4], paint: impl FnOnce(&mut Self)) {
        let saved = std::mem::replace(&mut self.colors, colors);
        paint(self);
        self.colors = saved;
    }
}
