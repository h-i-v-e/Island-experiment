//! Editable, self-contained flag recipes. Geometry is measured in fractions
//! of the enclosing panel. The first layer is the back of the flag.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const SCHEMA: u32 = 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Design {
    pub schema: u32,
    pub name: String,
    pub width: f64,
    pub height: f64,
    #[serde(default)]
    pub outline: Outline,
    #[serde(default = "cut_depth")]
    pub cut: f64,
    #[serde(default)]
    pub palette: BTreeMap<String, String>,
    #[serde(default)]
    pub locked_colors: Vec<String>,
    pub layers: Vec<Layer>,
    #[serde(default)]
    pub assets: BTreeMap<String, VectorArt>,
    #[serde(default, with = "crate::seed_value")]
    pub seed: u64,
    #[serde(default)]
    pub country: String,
    #[serde(default)]
    pub role: String,
}

impl Default for Design {
    fn default() -> Self {
        Self {
            schema: SCHEMA,
            name: "Untitled".into(),
            width: 9.,
            height: 5.,
            outline: Outline::Rectangle,
            cut: cut_depth(),
            palette: BTreeMap::new(),
            locked_colors: Vec::new(),
            layers: vec![],
            assets: BTreeMap::new(),
            seed: 0,
            country: String::new(),
            role: String::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VectorArt {
    pub svg: String,
    pub width: f64,
    pub height: f64,
    pub colors: Vec<String>,
}

macro_rules! choices {
    ($name:ident, $first:ident $(, $other:ident)*) => {
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "kebab-case")]
        pub enum $name { #[default] $first, $($other),* }
    };
}
choices!(Outline, Rectangle, Swallowtail, Pennant, Triple);
choices!(Direction, Horizontal, Vertical, Diagonal, Reverse);
choices!(CrossKind, Upright, Saltire, Burgundy, Maltese, Greek, Latin);
choices!(Clip, Rectangle, Circle, Shield, Diamond);
choices!(Fit, Contain, Hoist, Cover);
choices!(Layout, Original, Explorer);

fn cut_depth() -> f64 {
    0.2
}
fn center() -> f64 {
    0.5
}
fn one() -> f64 {
    1.
}
fn visible() -> bool {
    true
}
fn thickness() -> f64 {
    0.17
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layer {
    pub id: String,
    pub shape: Shape,
    #[serde(default)]
    pub paints: Vec<String>,
    #[serde(default = "center")]
    pub x: f64,
    #[serde(default = "center")]
    pub y: f64,
    #[serde(default = "one")]
    pub w: f64,
    #[serde(default = "one")]
    pub h: f64,
    #[serde(default)]
    pub rotation: f64,
    #[serde(default)]
    pub mirror: bool,
    #[serde(default)]
    pub locked: bool,
    #[serde(default = "visible")]
    pub visible: bool,
}

impl Layer {
    pub fn new(id: impl Into<String>, shape: Shape, paints: &[&str]) -> Self {
        Self {
            id: id.into(),
            shape,
            paints: paints.iter().map(|s| (*s).to_owned()).collect(),
            x: 0.5,
            y: 0.5,
            w: 1.,
            h: 1.,
            rotation: 0.,
            mirror: false,
            locked: false,
            visible: true,
        }
    }

    #[must_use]
    pub fn placed(mut self, x: f64, y: f64, w: f64, h: f64) -> Self {
        self.x = x;
        self.y = y;
        self.w = w;
        self.h = h;
        self
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Shape {
    Field,
    Disc,
    Bands {
        direction: Direction,
        weights: Vec<u16>,
    },
    Cross {
        #[serde(default)]
        variant: CrossKind,
        #[serde(default = "thickness")]
        thickness: f64,
        #[serde(default = "center")]
        offset: f64,
        #[serde(default)]
        border: f64,
    },
    Check {
        columns: u16,
        rows: u16,
        #[serde(default)]
        diamond: bool,
    },
    Motif {
        motif: String,
        #[serde(default)]
        parts: BTreeMap<String, String>,
    },
    Vector {
        asset: String,
        #[serde(default)]
        paint_map: BTreeMap<String, String>,
        #[serde(default)]
        fit: Fit,
    },
    Group {
        #[serde(default)]
        clip: Clip,
        layers: Vec<Layer>,
    },
}

impl Shape {
    pub fn motif(id: &str) -> Self {
        Self::Motif {
            motif: id.into(),
            parts: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImportMode {
    Flag,
    Emblem,
}

use crate::{FlagError, Result, import, import_svg, render};

pub const MAX_BUNDLE: usize = 16 * 1024 * 1024;

impl Design {
    /// Treat a saved recipe, including its embedded drawings, as untrusted input.
    pub fn from_json(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > MAX_BUNDLE {
            return Err(FlagError::Invalid("Design exceeds the 16 MiB limit".into()));
        }
        let design: Self = serde_json::from_slice(bytes)?;
        design.validate()?;
        Ok(design)
    }

    pub fn validate(&self) -> Result<()> {
        render(self, Layout::Original).map(drop)
    }

    fn contains_id(layers: &[Layer], id: &str) -> bool {
        layers.iter().any(|layer| layer.id == id ||
            matches!(&layer.shape, Shape::Group { layers, .. } if Self::contains_id(layers, id)))
    }

    fn attach(&mut self, art: VectorArt, mode: ImportMode) {
        let mut n = self.assets.len() + 1;
        let id = loop {
            let key = format!("drawing-{n}");
            if !self.assets.contains_key(&key) && !Self::contains_id(&self.layers, &key) {
                break key;
            }
            n += 1;
        };
        let asset = self
            .assets
            .iter()
            .find(|(_, entry)| entry.svg == art.svg)
            .map(|(key, _)| key.clone())
            .unwrap_or_else(|| {
                self.assets.insert(id.clone(), art);
                id.clone()
            });
        let whole = mode == ImportMode::Flag;
        let shape = Shape::Vector {
            asset,
            paint_map: BTreeMap::new(),
            fit: if whole { Fit::Hoist } else { Fit::Contain },
        };
        let layer = Layer::new(id, shape, &[]);
        self.layers.push(if whole {
            layer
        } else {
            layer.placed(0.5, 0.5, 0.8, 0.6)
        });
    }
}

/// Import an entire drawing or append a portable vector to an existing design.
/// With no base, emblem mode starts a new navy flag.
pub fn import_design(
    bytes: &[u8],
    mode: ImportMode,
    base: Option<Design>,
    name: &str,
) -> Result<Design> {
    import_with(
        bytes,
        ImportOptions {
            mode,
            trim: false,
            split: false,
        },
        base,
        name,
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImportOptions {
    pub mode: ImportMode,
    /// Trim transparent margins and add 5% breathing room around the emblem.
    pub trim: bool,
    /// Keep independent top-level groups as separately editable layers.
    pub split: bool,
}

pub fn import_with(
    bytes: &[u8],
    options: ImportOptions,
    base: Option<Design>,
    name: &str,
) -> Result<Design> {
    let ImportOptions { mode, trim, split } = options;
    if (mode == ImportMode::Flag && trim) || (mode == ImportMode::Emblem && split) {
        return Err(FlagError::Invalid(
            "Trim applies to emblems and split applies to complete flags".into(),
        ));
    }
    let parts = if split {
        import::import_svg_layers(bytes)?
    } else if trim {
        vec![import::import_svg_trimmed(bytes, 0.05)?]
    } else {
        vec![import_svg(bytes)?]
    };
    let art = parts
        .first()
        .ok_or_else(|| FlagError::Invalid("No visible artwork".into()))?;
    let mut design = match (mode, base) {
        (ImportMode::Flag, _) => Design {
            width: art.width,
            height: art.height,
            name: name.into(),
            ..Design::default()
        },
        (ImportMode::Emblem, Some(design)) => {
            design.validate()?;
            design
        }
        (ImportMode::Emblem, None) => Design {
            name: name.into(),
            layers: vec![Layer::new("field", Shape::Field, &["#172546"])],
            ..Design::default()
        },
    };
    for art in parts {
        design.attach(art, mode);
    }
    design.validate()?;
    Ok(design)
}
