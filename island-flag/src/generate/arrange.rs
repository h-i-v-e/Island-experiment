use std::collections::BTreeMap;

use super::{
    GenerationRequest, Role, Style,
    identity::{self, Dyes, Seed},
};
use crate::{CrossKind, Design, Direction, Layer, Outline, Shape, motifs};

const LIGHT: &[&str] = &["light", "accent", "linen", "shadow"];
const DARK: &[&str] = &["ground", "accent", "linen", "light"];

pub(super) fn swatches(dyes: Dyes) -> BTreeMap<String, String> {
    ["ground", "light", "accent", "shadow", "linen"]
        .into_iter()
        .zip(dyes.0.into_iter().chain(["#FFF5DB"]))
        .map(|(key, value)| (key.into(), value.into()))
        .collect()
}

pub(super) fn compose(request: &GenerationRequest) -> Design {
    let country = identity::name(request);
    let seed = Seed(request.seed).branch("flag-v1").branch(&country);
    let style = if request.style == Style::Auto {
        seed.branch("tradition").pick(&Style::ALL[1..])
    } else {
        request.style
    };
    let mut design = Design {
        name: format!("{} · {}", country, request.role),
        country,
        role: request.role.to_string(),
        palette: swatches(identity::palette(seed, style)),
        seed: request.seed,
        ..Design::default()
    };
    let figure = identity::emblem(seed, style);
    let complexity = request.complexity;
    let mut art = Painter {
        seed,
        figure,
        complexity,
        layers: &mut design.layers,
    };
    if request.role == Role::Naval {
        design.outline = if seed.branch("cut").index(4) == 0 {
            Outline::Triple
        } else {
            Outline::Swallowtail
        };
        design.cut = 0.19;
    }
    if complexity < 20 {
        art.simple(request.role);
    } else {
        match request.role {
            Role::National => art.national(),
            Role::Merchant => art.merchant(),
            Role::Naval => art.naval(),
        }
    }
    design
}

// Compositions place charges only inside clear panels. Circular backings are
// useful at crossings where several colours would otherwise cut the charge.
struct Painter<'a> {
    seed: Seed,
    figure: &'static str,
    complexity: u8,
    layers: &'a mut Vec<Layer>,
}

impl Painter<'_> {
    fn field(&mut self, color: &str) {
        self.layers
            .push(Layer::new("field", Shape::Field, &[color]));
    }

    fn bands(&mut self, direction: Direction, weights: &[u16], paints: &[&str]) {
        self.layers.push(Layer::new(
            "bands",
            Shape::Bands {
                direction,
                weights: weights.to_vec(),
            },
            paints,
        ));
    }

    fn cross(&mut self, variant: CrossKind, x: f64) {
        let edged = self.complexity >= 55;
        self.layers.push(Layer::new(
            "cross",
            Shape::Cross {
                variant,
                offset: x,
                thickness: if edged { 0.135 } else { 0.185 },
                border: if edged { 0.038 } else { 0. },
            },
            if edged {
                &["accent", "light"]
            } else {
                &["light", "light"]
            },
        ));
    }

    fn disc(&mut self, id: &str, color: &str, x: f64, size: f64) {
        self.layers
            .push(Layer::new(id, Shape::Disc, &[color]).placed(x, 0.5, size / 1.8, size));
    }

    fn roundel(&mut self, x: f64) {
        self.disc("ring", "light", x, 0.85);
        self.disc("disc", "ground", x, 0.79);
        self.charge(x, 0.5, 0.63, LIGHT);
    }

    fn charge(&mut self, x: f64, y: f64, size: f64, paints: &[&str]) {
        let shape = motif(
            self.figure,
            self.seed.branch("decorations"),
            self.complexity,
        );
        let mut layer = Layer::new("emblem", shape, paints).placed(x, y, size / 1.8, size);
        if self.figure == "crescent" && paints == LIGHT {
            // The companion sits directly on the field, not inside the moon.
            layer.paints[1] = "linen".into();
        }
        self.layers.push(layer);
    }

    fn stars(&mut self, x: f64, spacing: f64) {
        for (id, cx) in [("hoist-star", x - spacing), ("fly-star", x + spacing)] {
            self.layers
                .push(Layer::new(id, Shape::motif("star"), LIGHT).placed(cx, 0.5, 0.095, 0.17));
        }
    }

    fn simple(&mut self, role: Role) {
        match role {
            Role::Merchant => self.bands(Direction::Horizontal, &[1; 5], &["ground", "light"]),
            Role::Naval => {
                self.field("ground");
                self.cross(CrossKind::Upright, 0.36);
            }
            Role::National => match self.seed.branch("layout").index(5) {
                0 => self.bands(Direction::Vertical, &[2, 1, 2], &["ground", "light"]),
                1 => self.bands(
                    Direction::Horizontal,
                    &[1, 1, 1],
                    &["ground", "light", "accent"],
                ),
                2 => self.bands(
                    Direction::Diagonal,
                    &[3, 1, 3],
                    &["ground", "light", "accent"],
                ),
                index => {
                    self.field("ground");
                    self.cross(
                        if index == 3 {
                            CrossKind::Saltire
                        } else {
                            CrossKind::Upright
                        },
                        0.5,
                    );
                }
            },
        }
    }

    fn national(&mut self) {
        match self.seed.branch("layout").index(9) {
            0 | 1 => {
                self.field("ground");
                self.charge(0.5, 0.5, 0.8, LIGHT);
                if self.complexity >= 50 {
                    self.stars(0.5, 0.35);
                }
            }
            2 => {
                self.bands(
                    Direction::Horizontal,
                    &[8, 1, 1],
                    &["ground", "light", "accent"],
                );
                self.charge(0.5, 0.41, 0.65, LIGHT);
            }
            3 => {
                self.bands(Direction::Vertical, &[1, 2, 1], &["ground", "light"]);
                self.charge(0.5, 0.5, 0.74, DARK);
            }
            4 => {
                self.bands(
                    Direction::Vertical,
                    &[1, 2, 5],
                    &["ground", "light", "ground"],
                );
                self.charge(0.69, 0.5, 0.77, LIGHT);
            }
            5 => {
                self.field("ground");
                self.cross(CrossKind::Upright, 0.37);
                self.roundel(0.37);
            }
            6 => {
                self.bands(Direction::Horizontal, &[1, 6, 1], &["light", "ground"]);
                self.charge(0.5, 0.5, 0.62, LIGHT);
            }
            7 => {
                self.layers.push(Layer::new(
                    "quarters",
                    Shape::Check {
                        columns: 2,
                        rows: 2,
                        diamond: false,
                    },
                    &["ground", "accent"],
                ));
                self.roundel(0.5);
            }
            _ => {
                self.bands(Direction::Diagonal, &[1, 1], &["ground", "light"]);
                self.disc("ring", "light", 0.5, 0.84);
                self.disc("disc", "ground", 0.5, 0.78);
                self.charge(0.5, 0.5, 0.62, LIGHT);
            }
        }
    }

    fn merchant(&mut self) {
        self.complexity = self.complexity.min(35);
        match self.seed.branch("merchant").index(4) {
            0 => {
                self.bands(Direction::Horizontal, &[4, 1], &["ground", "light"]);
                self.charge(0.23, 0.4, 0.59, LIGHT);
            }
            1 => {
                self.bands(
                    Direction::Vertical,
                    &[4, 1, 1],
                    &["ground", "light", "accent"],
                );
                self.charge(1. / 3., 0.5, 0.78, LIGHT);
            }
            2 => {
                self.bands(Direction::Horizontal, &[1; 5], &["ground", "light"]);
                self.layers.push(
                    Layer::new("canton", Shape::Field, &["ground"]).placed(0.20, 0.30, 0.40, 0.60),
                );
                self.charge(0.20, 0.30, 0.49, LIGHT);
            }
            _ => {
                self.bands(Direction::Horizontal, &[1, 3, 1], &["ground", "light"]);
                self.charge(0.5, 0.5, 0.49, DARK);
            }
        }
    }

    fn naval(&mut self) {
        match self.seed.branch("naval").index(4) {
            0 => {
                self.bands(Direction::Horizontal, &[1, 9, 1], &["light", "ground"]);
                self.charge(0.40, 0.5, 0.71, LIGHT);
                self.stars(0.40, 0.28);
            }
            1 => {
                self.field("ground");
                self.cross(CrossKind::Upright, 0.32);
                self.roundel(0.32);
            }
            2 => {
                self.field("ground");
                self.cross(CrossKind::Saltire, 0.5);
                self.roundel(0.5);
            }
            _ => {
                self.bands(
                    Direction::Vertical,
                    &[4, 1, 2],
                    &["light", "ground", "accent"],
                );
                self.charge(2. / 7., 0.5, 0.79, DARK);
            }
        }
    }
}

pub(super) fn motif(id: &str, seed: Seed, complexity: u8) -> Shape {
    let parts = motifs::options(id)
        .iter()
        .map(|&(slot, choices)| {
            let choice = match slot {
                "left-claw" | "right-claw" if complexity < 75 => "empty",
                "crown" | "shield" | "pennant" if complexity < 45 => "none",
                "rays" if complexity < 35 => "none",
                "rays" => seed.branch(slot).pick(&["flaming", "straight"]),
                _ => seed.branch(slot).pick(choices),
            };
            (slot.to_owned(), choice.to_owned())
        })
        .collect();
    Shape::Motif {
        motif: id.into(),
        parts,
    }
}
