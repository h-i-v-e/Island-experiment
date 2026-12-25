//! Resolve relative layout once. The same document feeds vector export and PNG.
use crate::{
    Clip, Design, Fit, FlagError, Layer, Layout, Outline, Result, SCHEMA, Shape, import, motifs,
    shapes,
};
use std::{
    collections::{BTreeMap, HashSet},
    fmt::Write,
};

const MAX_SVG: usize = 8 * 1024 * 1024;

/// Validated standalone XML. Construction stays private to the compositor.
#[derive(Debug)]
pub struct RenderedSvg {
    svg: String,
    pub(crate) ratio: f64,
}

impl RenderedSvg {
    pub fn as_str(&self) -> &str {
        &self.svg
    }
    pub fn into_string(self) -> String {
        self.svg
    }
}

pub fn render(design: &Design, layout: Layout) -> Result<RenderedSvg> {
    validate_header(design)?;
    let ratio = match layout {
        Layout::Original => design.width / design.height,
        Layout::Explorer => 1.8,
    };
    let h = (4096. / ratio).min(800.);
    let w = ratio * h;
    let mut composer = Composer {
        design,
        seen: HashSet::new(),
        used: HashSet::new(),
        hidden_bytes: 0,
        svg: format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}"><title>{}</title>"#,
            escaped(&design.name)
        ),
    };
    let outline = design.outline != Outline::Rectangle;
    if outline {
        composer.outline(w, h);
    }
    composer.layers(&design.layers, w, h, 0)?;
    if outline {
        composer.svg.push_str("</g>");
    }
    composer.svg.push_str("</svg>");

    // An unused drawing may be re-enabled by a subsequent edit.
    for (asset, art) in &design.assets {
        if !composer.used.contains(asset.as_str()) {
            import::fragment(art, "unused", &BTreeMap::new())?;
        }
    }
    Ok(RenderedSvg {
        svg: composer.svg,
        ratio,
    })
}

fn escaped(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn invalid(message: impl Into<String>) -> FlagError {
    FlagError::Invalid(message.into())
}

fn labeled(s: &str, limit: usize) -> bool {
    s.len() <= limit
        && !s
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}'))
}

fn hex(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
}

fn validate_header(d: &Design) -> Result<()> {
    if d.schema != SCHEMA {
        return Err(invalid(format!("Unsupported flag schema {}", d.schema)));
    }
    if !labeled(&d.name, 256) || !labeled(&d.country, 256) || !labeled(&d.role, 96) {
        return Err(invalid(
            "Invalid or excessively long flag name, country or role",
        ));
    }
    if !(0. ..=0.9).contains(&d.cut)
        || !(0.05..=20.).contains(&(d.width / d.height))
        || !(0. ..=1e6).contains(&d.width)
        || !(0. ..=1e6).contains(&d.height)
    {
        return Err(invalid("Invalid dimensions, aspect ratio or cut depth"));
    }
    if d.palette.len() > 128
        || d.palette
            .iter()
            .any(|(k, v)| k.is_empty() || k.starts_with('#') || !labeled(k, 96) || !hex(v))
    {
        return Err(invalid("Palette entries need a name and a #RRGGBB colour"));
    }
    if d.locked_colors
        .iter()
        .any(|key| !d.palette.contains_key(key))
    {
        return Err(invalid("A locked colour is missing from the palette"));
    }
    if d.assets.len() > 64
        || d.assets.iter().any(|(id, art)| {
            id.is_empty() || !labeled(id, 96) || art.colors.iter().any(|s| !hex(s))
        })
        || d.assets.values().map(|art| art.svg.len()).sum::<usize>() > MAX_SVG
    {
        return Err(invalid("Invalid or excessive embedded artwork"));
    }
    Ok(())
}

struct Composer<'a> {
    design: &'a Design,
    seen: HashSet<&'a str>,
    used: HashSet<&'a str>,
    // Hidden drawings are still checked. Charge them against the same work
    // budget even when the parent group is subsequently hidden too.
    hidden_bytes: usize,
    svg: String,
}

impl<'a> Composer<'a> {
    fn paint(&self, name: &'a str) -> Result<&'a str> {
        if hex(name) {
            return Ok(name);
        }
        self.design
            .palette
            .get(name)
            .map(String::as_str)
            .ok_or_else(|| {
                invalid(format!(
                    "Unknown paint {name:?}. Choose a palette slot or #RRGGBB."
                ))
            })
    }

    fn outline(&mut self, w: f64, h: f64) {
        let tip = (1. - self.design.cut) * w;
        let mid = h / 2.;
        let d = match self.design.outline {
            Outline::Rectangle => return,
            Outline::Swallowtail => format!("M0 0H{w}L{tip} {mid}L{w} {h}H0Z"),
            Outline::Pennant => format!("M0 0L{w} {mid}L0 {h}Z"),
            Outline::Triple => format!(
                "M0 0H{w}L{tip} {}L{w} {mid}L{tip} {}L{w} {h}H0Z",
                h * 0.25,
                h * 0.75
            ),
        };
        write!(self.svg,r#"<defs><clipPath id="cloth"><path d="{d}"/></clipPath></defs><g clip-path="url(#cloth)">"#).unwrap();
    }

    fn layers(
        &mut self,
        layers: &'a [Layer],
        parent_w: f64,
        parent_h: f64,
        depth: usize,
    ) -> Result<()> {
        if depth > 8 {
            return Err(invalid("Groups are limited to eight levels"));
        }
        for layer in layers {
            let mark = self.svg.len();
            if self.seen.len() >= 512 {
                return Err(invalid("Maximum of 512 layers per design"));
            }
            if !labeled(&layer.id, 96) || layer.id.is_empty() || !self.seen.insert(&layer.id) {
                return Err(invalid(format!(
                    "Invalid or duplicate layer ID {:?}",
                    layer.id
                )));
            }
            let w = layer.w * parent_w;
            let h = layer.h * parent_h;
            validate_layer(layer, w, h)?;
            let n = self.seen.len();
            let x = layer.x * parent_w;
            let y = layer.y * parent_h;
            let flip = if layer.mirror { -1 } else { 1 };
            write!(self.svg,r#"<g id="layer-{n}" data-name="{}" transform="translate({x} {y}) rotate({}) scale({flip} 1) translate({} {})">"#,
                escaped(&layer.id),layer.rotation,-w/2.,-h/2.).unwrap();
            self.shape(layer, w, h, depth)?;
            self.svg.push_str("</g>");
            if self.svg.len() + self.hidden_bytes > MAX_SVG {
                return Err(invalid("Expanded flag exceeds 8 MiB"));
            }
            if !layer.visible {
                self.hidden_bytes += self.svg.len() - mark;
                self.svg.truncate(mark);
            }
        }
        Ok(())
    }

    fn shape(&mut self, layer: &'a Layer, w: f64, h: f64, depth: usize) -> Result<()> {
        let mut swatches = [""; 64];
        for (dest, key) in swatches.iter_mut().zip(&layer.paints) {
            *dest = self.paint(key)?;
        }
        let colors = &swatches[..layer.paints.len()];
        match &layer.shape {
            Shape::Motif { motif, parts } => {
                let inks = std::array::from_fn(|i| colors[i % colors.len()]);
                let mark = motifs::draw(motif, &inks, parts)?;
                write!(
                    self.svg,
                    r#"<g transform="translate({} {}) scale({})">{mark}</g>"#,
                    w / 2.,
                    h / 2.,
                    w.min(h) / 200.
                )
                .unwrap();
            }
            Shape::Group { clip, layers } => {
                self.clip(*clip, w, h);
                self.layers(layers, w, h, depth + 1)?;
                self.svg.push_str("</g>");
            }
            Shape::Vector {
                asset,
                paint_map,
                fit,
            } => {
                let art = self
                    .design
                    .assets
                    .get(asset)
                    .ok_or_else(|| invalid(format!("Missing SVG asset {asset}")))?;
                self.used.insert(asset);
                let mapping = paint_map
                    .iter()
                    .map(|(k, v)| Ok((k.clone(), self.paint(v)?.to_owned())))
                    .collect::<Result<BTreeMap<_, _>>>()?;
                let svg = import::fragment(art, &format!("v{}", self.seen.len()), &mapping)?;
                let sx = w / art.width;
                let sy = h / art.height;
                let scale = if *fit == Fit::Cover {
                    sx.max(sy)
                } else {
                    sx.min(sy)
                };
                let dx = if *fit == Fit::Hoist {
                    0.
                } else {
                    (w - scale * art.width) / 2.
                };
                let dy = (h - scale * art.height) / 2.;
                if *fit == Fit::Cover {
                    self.clip(Clip::Rectangle, w, h);
                }
                write!(
                    self.svg,
                    r#"<g transform="translate({dx} {dy}) scale({scale})">{svg}</g>"#
                )
                .unwrap();
                if *fit == Fit::Cover {
                    self.svg.push_str("</g>");
                }
            }
            shape => {
                let clip = !matches!(shape, Shape::Field | Shape::Disc);
                if clip {
                    self.clip(Clip::Rectangle, w, h);
                }
                shapes::paint(&mut self.svg, shape, colors, w, h);
                if clip {
                    self.svg.push_str("</g>");
                }
            }
        }
        Ok(())
    }

    fn clip(&mut self, clip: Clip, w: f64, h: f64) {
        let id = self.seen.len();
        write!(self.svg, r#"<defs><clipPath id="panel-{id}">"#).unwrap();
        match clip {
            Clip::Rectangle => write!(self.svg, r#"<rect width="{w}" height="{h}"/>"#),
            Clip::Circle => write!(
                self.svg,
                r#"<circle cx="{}" cy="{}" r="{}"/>"#,
                w / 2.,
                h / 2.,
                w.min(h) / 2.
            ),
            Clip::Diamond => write!(
                self.svg,
                r#"<path d="M{} 0L{w} {}L{} {h}L0 {}Z"/>"#,
                w / 2.,
                h / 2.,
                w / 2.,
                h / 2.
            ),
            Clip::Shield => write!(
                self.svg,
                r#"<path d="M0 0H{w}V{}Q{w} {} {} {h}Q0 {} 0 {}Z"/>"#,
                h * 0.4,
                h * 0.8,
                w / 2.,
                h * 0.8,
                h * 0.4
            ),
        }
        .unwrap();
        write!(
            self.svg,
            r#"</clipPath></defs><g clip-path="url(#panel-{id})">"#
        )
        .unwrap();
    }
}

fn validate_layer(layer: &Layer, w: f64, h: f64) -> Result<()> {
    let error = |reason: &str| invalid(format!("Layer {:?}: {reason}", layer.id));
    if ![layer.x, layer.y].iter().all(|v| (-1. ..=2.).contains(v))
        || ![layer.w, layer.h].iter().all(|v| (0.001..=4.).contains(v))
        || !(-360. ..=360.).contains(&layer.rotation)
        || !(1e-6..=65536.).contains(&w)
        || !(1e-6..=65536.).contains(&h)
    {
        return Err(error("position, rotation or size out of range"));
    }
    if layer.paints.len() > 64
        || (layer.paints.is_empty()
            && !matches!(layer.shape, Shape::Group { .. } | Shape::Vector { .. }))
    {
        return Err(error("choose between 1 and 64 paints"));
    }
    match &layer.shape {
        Shape::Bands { weights, .. }
            if weights.is_empty() || weights.len() > 64 || weights.contains(&0) =>
        {
            Err(error("provide 1–64 positive band weights"))
        }
        Shape::Cross {
            offset,
            thickness,
            border,
            ..
        } if !(0. ..=1.).contains(offset)
            || !(0.001..=1.).contains(thickness)
            || !(0. ..=0.45).contains(border) =>
        {
            Err(error("invalid cross position or thickness"))
        }
        Shape::Check { rows, columns, .. }
            if !(1..=32).contains(rows) || !(1..=32).contains(columns) =>
        {
            Err(error("checks require 1–32 columns and rows"))
        }
        _ => Ok(()),
    }
}
