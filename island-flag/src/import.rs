//! SVG input is converted to a small, inert set of primitives before it is saved.
//! A recipe on disk is untrusted too. Never paste even a saved SVG into a flag.
mod validate;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

use resvg::usvg;
use roxmltree::{Document, Node};

use crate::{FlagError, Result, VectorArt};

const MAX_INPUT: usize = 2 * 1024 * 1024;

fn invalid(reason: impl Into<String>) -> FlagError {
    FlagError::Invalid(reason.into())
}

fn document(bytes: &[u8]) -> Result<Document<'_>> {
    if bytes.len() > MAX_INPUT {
        return Err(invalid("SVG exceeds 2 MiB. Simplify the drawing first."));
    }
    let text =
        std::str::from_utf8(bytes).map_err(|_| invalid("Use an uncompressed UTF-8 SVG file."))?;
    let options = roxmltree::ParsingOptions {
        allow_dtd: false,
        nodes_limit: 65_536,
        entity_resolver: None,
    };
    Document::parse_with_options(text, options)
        .map_err(|e| invalid(format!("Invalid SVG XML: {e}")))
}

/// Convert a drawing into a self-contained vector asset. Source dimensions
/// are retained in CSS pixels, even for off-centre or negative view boxes.
pub fn import_svg(bytes: &[u8]) -> Result<VectorArt> {
    import(bytes, None)
}

/// Crop a drawing to its visible bounds, with a fraction of the visible width
/// and height added to each side. The original vectors and their strokes survive.
pub fn import_svg_trimmed(bytes: &[u8], margin_fraction: f64) -> Result<VectorArt> {
    if !(0.0..=1.0).contains(&margin_fraction) {
        return Err(invalid("SVG margin must be between 0 and 1."));
    }
    import(bytes, Some(margin_fraction))
}

/// Split independent top-level groups in painter order. Keep each group's
/// original canvas so placing all layers at the same bounds restores the flag.
pub fn import_svg_layers(bytes: &[u8]) -> Result<Vec<VectorArt>> {
    let doc = document(bytes)?;
    validate::source(&doc)?;
    let root = doc.root_element();
    if root.has_attribute("opacity")
        || root.has_attribute("clip-path")
        || root.attribute("style").is_some_and(|style| {
            style.split(';').any(|property| {
                matches!(
                    property.split(':').next().map(str::trim),
                    Some("opacity" | "clip-path")
                )
            })
        })
    {
        return Err(invalid(
            "A shared clip or opacity requires importing the whole flag.",
        ));
    }
    let mut groups = Vec::new();
    for node in root.children().filter(Node::is_element) {
        match node.tag_name().name() {
            "defs" | "title" | "desc" | "metadata" | "namedview" => {}
            "g" if groups.len() < 16 => groups.push(node.range()),
            _ => {
                return Err(invalid(
                    "Split requires 2–16 independent top-level groups. Group each visible layer or import the whole flag.",
                ));
            }
        }
    }
    if groups.len() < 2 {
        return Err(invalid("Split requires at least two top-level groups."));
    }
    // Re-parse each selection with its original root and shared definitions.
    // Cross-group references therefore fail instead of silently changing shape.
    let mut layers = Vec::with_capacity(groups.len());
    let mut remaining = crate::MAX_BUNDLE;
    let input = doc.input_text();
    let mut selected = String::with_capacity(input.len());
    for keep in &groups {
        selected.clear();
        let mut start = 0;
        for group in &groups {
            if group != keep {
                selected.push_str(&input[start..group.start]);
                start = group.end;
            }
        }
        selected.push_str(&input[start..]);
        let art = import_svg(selected.as_bytes())?;
        // Reserve room for JSON escaping, the colour list and per-layer data.
        let cost = art.svg.len() * 2 + art.colors.len() * 10 + 512;
        remaining = remaining.checked_sub(cost).ok_or_else(|| {
            invalid("The split layers exceed the design size limit. Simplify the drawing.")
        })?;
        layers.push(art);
    }
    Ok(layers)
}

fn import(bytes: &[u8], margin: Option<f64>) -> Result<VectorArt> {
    let doc = document(bytes)?;
    validate::source(&doc)?;
    let resolvers = usvg::Resolvers {
        image_href: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _, _| None),
            resolve_string: Box::new(|_, _, _| None),
        },
    };
    let options = usvg::Options {
        max_depth: 64,
        ..Default::default()
    };
    let tree = usvg::Tree::from_xmltree(&doc, &options, &resolvers)
        .map_err(|e| invalid(format!("Cannot convert SVG: {e}")))?;
    let width = f64::from(tree.size().width());
    let height = f64::from(tree.size().height());
    validate::size(width, height)?;
    let frame = frame(&tree, margin)?;

    // usvg resolves uses, units, style inheritance and viewBox transforms.
    // Rebuild the output from these resolved elements, never the original XML.
    let xml = tree.to_string(&usvg::WriteOptions {
        indent: usvg::Indent::None,
        ..Default::default()
    });
    let canonical = document(xml.as_bytes())?;
    let mut palette = BTreeSet::new();
    let mut svg = frame.open_svg();
    let prefix = if margin.is_some() {
        // Retain the old viewport even if the new margin extends outside it.
        // Otherwise previously hidden shapes can appear in the transparent rim.
        write!(svg, r#"<defs><clipPath id="viewport"><path d="M0 0H{width}V{height}H0Z"/></clipPath></defs><g transform="translate({} {})" clip-path="url(#viewport)">"#, -frame.x, -frame.y).unwrap();
        "trim-"
    } else {
        ""
    };
    write_content(
        &canonical,
        &mut svg,
        prefix,
        &BTreeMap::new(),
        Some(&mut palette),
    )?;
    if margin.is_some() {
        svg.push_str("</g>");
    }
    svg.push_str("</svg>");
    if svg.len() > MAX_INPUT {
        return Err(invalid(
            "Expanded SVG exceeds 2 MiB. Simplify repeated shapes.",
        ));
    }
    Ok(VectorArt {
        svg,
        width: frame.width,
        height: frame.height,
        colors: palette.into_iter().collect(),
    })
}

struct Frame {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl Frame {
    fn open_svg(&self) -> String {
        let (width, height) = (self.width, self.height);
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}">"#
        )
    }
}

// Path bounds alone miss clipping and invisible fills. Only use the raster
// to locate the edges. Keep the original curves at every export resolution.
fn frame(tree: &usvg::Tree, margin: Option<f64>) -> Result<Frame> {
    use resvg::tiny_skia::{Pixmap, Transform};
    let size = tree.size();
    let pixels = if margin.is_some() { 1024.0 } else { 256.0 };
    let scale = pixels / size.width().max(size.height());
    let width = (size.width() * scale).ceil().max(1.) as u32;
    let height = (size.height() * scale).ceil().max(1.) as u32;
    crate::texture::check_surfaces(tree, width, height)?;
    let mut preview =
        Pixmap::new(width, height).ok_or_else(|| invalid("Cannot allocate SVG preview."))?;
    resvg::render(
        tree,
        Transform::from_scale(scale, scale),
        &mut preview.as_mut(),
    );

    let stride = preview.width() as usize;
    let mut visible = preview
        .pixels()
        .iter()
        .enumerate()
        .filter(|(_, p)| p.alpha() != 0)
        .map(|(i, _)| (i % stride, i / stride));
    let (x, y) = visible
        .next()
        .ok_or_else(|| invalid("Empty SVG. Check the drawing's opacity, bounds and viewBox."))?;
    let Some(margin) = margin else {
        return Ok(Frame {
            x: 0.,
            y: 0.,
            width: size.width().into(),
            height: size.height().into(),
        });
    };
    let (left, top, right, bottom) = visible.fold((x, y, x, y), |(l, t, r, b), (x, y)| {
        (l.min(x), t.min(y), r.max(x), b.max(y))
    });
    let unit = 1. / f64::from(scale);
    let width = (right + 1 - left) as f64 * unit;
    let height = (bottom + 1 - top) as f64 * unit;
    let result = Frame {
        x: left as f64 * unit - width * margin,
        y: top as f64 * unit - height * margin,
        width: width * (1. + 2. * margin),
        height: height * (1. + 2. * margin),
    };
    validate::size(result.width, result.height)?;
    Ok(result)
}

/// Convert a saved asset to safe, instance-local markup. The caller places
/// the resulting group using the asset's width and height. Paint mappings
/// contain literal #RRGGBB colours, never CSS or references to other layers.
pub fn fragment(
    art: &VectorArt,
    prefix: &str,
    colors: &BTreeMap<String, String>,
) -> Result<String> {
    if !validate::identifier(prefix) {
        return Err(invalid("Invalid SVG instance prefix."));
    }
    let mut mapping = BTreeMap::new();
    for (src, dst) in colors {
        if !hex_color(src) || !hex_color(dst) {
            return Err(invalid("SVG paint mappings require #RRGGBB colours."));
        }
        // Normalize once, so mixed-case player swatches work too.
        if mapping
            .insert(src.to_ascii_uppercase(), dst.as_str())
            .is_some()
        {
            return Err(invalid("A source colour can only be remapped once."));
        }
    }
    validate::size(art.width, art.height)?;
    let doc = document(art.svg.as_bytes())?;
    let root = doc.root_element();
    let view = root
        .attribute("viewBox")
        .and_then(|s| s.parse::<svgtypes::ViewBox>().ok());
    if !matches!(view, Some(v) if v.x == 0.0 && v.y == 0.0 && v.w == art.width && v.h == art.height)
    {
        return Err(invalid(
            "Saved SVG dimensions do not match its viewBox. Reimport the drawing.",
        ));
    }
    // The SVG viewport clips overflowing artwork, even when a player uses it
    // as a small crest inside a much larger flag.
    let mut out = format!(
        r#"<defs><clipPath id="{prefix}-canvas"><rect width="{}" height="{}"/></clipPath></defs><g clip-path="url(#{prefix}-canvas)">"#,
        art.width, art.height
    );
    write_content(&doc, &mut out, &format!("{prefix}-art-"), &mapping, None)?;
    out.push_str("</g>");
    Ok(out)
}

fn hex_color(value: &str) -> bool {
    value.len() == 7
        && value.starts_with('#')
        && value.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
}

fn write_content(
    doc: &Document<'_>,
    out: &mut String,
    prefix: &str,
    colors: &BTreeMap<String, &str>,
    palette: Option<&mut BTreeSet<String>>,
) -> Result<()> {
    validate::canonical(doc)?;
    write_children(doc.root_element(), out, prefix, colors, palette)
}

fn write_children(
    node: Node<'_, '_>,
    out: &mut String,
    prefix: &str,
    colors: &BTreeMap<String, &str>,
    mut palette: Option<&mut BTreeSet<String>>,
) -> Result<()> {
    for child in node.children().filter(Node::is_element) {
        let tag = child.tag_name().name();
        write!(out, "<{tag}").unwrap();
        write_attributes(child, out, prefix, colors, palette.as_deref_mut())?;
        if child.has_children() {
            out.push('>');
            write_children(child, out, prefix, colors, palette.as_deref_mut())?;
            write!(out, "</{tag}>").unwrap();
        } else {
            out.push_str("/>");
        }
    }
    Ok(())
}

fn write_attributes(
    node: Node<'_, '_>,
    out: &mut String,
    prefix: &str,
    colors: &BTreeMap<String, &str>,
    mut palette: Option<&mut BTreeSet<String>>,
) -> Result<()> {
    for attr in node.attributes() {
        let value = attr.value().trim();
        // Resolved primitives contain no free text or CSS. Enforce this again
        // for persisted artwork so no raw string can escape an XML attribute.
        if value.contains(['"', '<', '>', '&', '\\']) {
            return Err(invalid("Invalid saved SVG attribute."));
        }
        write!(out, " {}=\"", attr.name()).unwrap();
        if attr.name() == "id" {
            out.push_str(prefix);
            out.push_str(value);
        } else if let Some(id) = value
            .strip_prefix("url(#")
            .and_then(|v| v.strip_suffix(')'))
        {
            write!(out, "url(#{prefix}{id})").unwrap();
        } else if matches!(attr.name(), "fill" | "stroke" | "stop-color") && hex_color(value) {
            if let Some(palette) = palette.as_deref_mut() {
                let key = value.to_ascii_uppercase();
                out.push_str(&key);
                palette.insert(key);
            } else if colors.is_empty() {
                out.push_str(value);
            } else {
                let key = value.to_ascii_uppercase();
                out.push_str(colors.get(&key).copied().unwrap_or(value));
            }
        } else {
            out.push_str(value);
        }
        out.push('"');
    }
    Ok(())
}
