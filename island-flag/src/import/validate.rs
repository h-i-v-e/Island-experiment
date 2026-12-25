//! Check the supported subset before usvg can expand a reference or discard
//! an unsupported feature. Saved, flattened SVG uses a narrower vocabulary.
use std::collections::HashMap;

use roxmltree::{Document, Node, NodeId};
use svgtypes::{Length, LengthUnit, NumberListParser, PathParser, Transform, ViewBox};

use super::{hex_color, invalid};
use crate::{FlagError, Result};

const SVG: &str = "http://www.w3.org/2000/svg";
const XLINK: &str = "http://www.w3.org/1999/xlink";
const SODIPODI: &str = "http://sodipodi.sourceforge.net/DTD/sodipodi-0.dtd";
const INKSCAPE: &str = "http://www.inkscape.org/namespaces/inkscape";
const MAX_ELEMENTS: usize = 20_000;
const MAX_COMMANDS: usize = 200_000;
const MAX_DEPTH: usize = 64;
const MAX_COORD: f64 = 10_000_000.0;

pub(super) fn source(doc: &Document<'_>) -> Result<()> {
    check(doc, false)
}

pub(super) fn canonical(doc: &Document<'_>) -> Result<()> {
    check(doc, true)
}

pub(super) fn identifier(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 256
        && id
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'))
}

pub(super) fn size(w: f64, h: f64) -> Result<()> {
    if !(0.001..=MAX_COORD).contains(&w) || !(0.001..=MAX_COORD).contains(&h) {
        return Err(invalid(
            "SVG canvas dimensions must be positive and finite.",
        ));
    }
    Ok(())
}

fn error(node: Node<'_, '_>, reason: &str) -> FlagError {
    let tag = node.tag_name().name();
    let id = node
        .ancestors()
        .find_map(|n| n.attribute("id"))
        .unwrap_or("");
    let line = node.document().text_pos_at(node.range().start).row;
    invalid(format!("SVG <{tag}> {id} on line {line}: {reason}"))
}

#[derive(Default)]
struct Work {
    commands: usize,
    bytes: usize,
    references: Vec<NodeId>,
}

fn check(doc: &Document<'_>, saved: bool) -> Result<()> {
    let root = doc.root_element();
    if root.tag_name().name() != "svg" {
        return Err(invalid("Expected an SVG document."));
    }
    canvas(root)?;
    let mut ids = HashMap::new();
    let mut elements = 0;
    for node in doc.descendants() {
        if node.is_pi() {
            return Err(invalid(
                "Remove external stylesheets and XML processing instructions.",
            ));
        }
        if !node.is_element() {
            continue;
        }
        elements += 1;
        if elements > MAX_ELEMENTS || node.ancestors().nth(MAX_DEPTH + 1).is_some() {
            return Err(invalid("SVG exceeds 20,000 elements or 64 nested levels."));
        }
        if let Some(id) = node.attribute("id")
            && (!identifier(id) || ids.insert(id, node.id()).is_some())
        {
            return Err(error(node, "Invalid or duplicate SVG ID."));
        }
    }

    let mut work = HashMap::with_capacity(elements);
    for node in doc.descendants().filter(Node::is_element) {
        let mut cost = Work::default();
        validate_node(node, saved, &ids, &mut cost)?;
        work.insert(node.id(), cost);
    }
    Expansion::default().visit(root, 1, &work)
}

// Charge repeated instances before expanding them. A small file can contain
// exponentially many uses, gradient links, clip shapes or long path strings.
#[derive(Default)]
struct Expansion {
    elements: usize,
    commands: usize,
    bytes: usize,
}

impl Expansion {
    fn visit(
        &mut self,
        node: Node<'_, '_>,
        depth: usize,
        work: &HashMap<NodeId, Work>,
    ) -> Result<()> {
        if depth > MAX_DEPTH {
            return Err(error(
                node,
                "SVG references form a cycle or exceed 64 levels.",
            ));
        }
        let item = &work[&node.id()];
        self.elements += 1;
        self.commands += item.commands;
        self.bytes += item.bytes;
        if self.elements > MAX_ELEMENTS * 2
            || self.commands > MAX_COMMANDS
            || self.bytes > super::MAX_INPUT * 4
        {
            return Err(invalid(
                "SVG expansion budget exceeded. Reduce repeated artwork or simplify paths.",
            ));
        }
        for child in node.children().filter(Node::is_element) {
            self.visit(child, depth + 1, work)?;
        }
        for &link in &item.references {
            let target = node
                .document()
                .get_node(link)
                .expect("ID collected from same document");
            self.visit(target, depth + 1, work)?;
        }
        Ok(())
    }
}

fn canvas(root: Node<'_, '_>) -> Result<()> {
    let has_view = root.has_attribute("viewBox");
    for dim in ["width", "height"] {
        let Some(value) = root.attribute(dim) else {
            if has_view {
                continue;
            }
            return Err(error(
                root,
                "Supply a viewBox or absolute width and height.",
            ));
        };
        let length = value
            .trim()
            .parse::<Length>()
            .map_err(|_| error(root, "Invalid canvas dimension."))?;
        if length.number <= 0.0
            || length.number > MAX_COORD
            || !has_view
                && matches!(
                    length.unit,
                    LengthUnit::Percent | LengthUnit::Em | LengthUnit::Ex
                )
        {
            return Err(error(
                root,
                "Supply positive absolute dimensions or a valid viewBox.",
            ));
        }
    }
    Ok(())
}

fn check_element(node: Node<'_, '_>, saved: bool) -> Result<()> {
    let reason = match node.tag_name().name() {
        "svg" if node.parent_element().is_none() || !saved => return Ok(()),
        "g" | "defs" | "path" | "clipPath" | "linearGradient" | "radialGradient" | "stop" => {
            return Ok(());
        }
        "rect" | "circle" | "ellipse" | "line" | "polygon" | "polyline" | "symbol" | "use"
        | "title" | "desc" | "metadata"
            if !saved =>
        {
            return Ok(());
        }
        "text" | "tspan" | "textPath" => "Convert lettering to outlined paths before importing.",
        "filter" | "mask" | "pattern" => "Expand effects, masks and patterns into paths.",
        "image" => "Convert bitmap artwork to paths. Linked and embedded images are disabled.",
        "style" => "Use inline presentation attributes instead of a stylesheet.",
        _ => "Unsupported SVG element. Export a plain static SVG.",
    };
    Err(error(node, reason))
}

fn validate_node(
    node: Node<'_, '_>,
    saved: bool,
    ids: &HashMap<&str, NodeId>,
    work: &mut Work,
) -> Result<()> {
    let svg = matches!(node.tag_name().namespace(), None | Some(SVG));
    if !svg
        && !saved
        && (node
            .ancestors()
            .any(|n| n.has_tag_name("metadata") || n.has_tag_name((SODIPODI, "namedview"))))
    {
        return Ok(());
    }
    if !svg {
        return Err(error(node, "Unsupported element namespace."));
    }
    check_element(node, saved)?;
    for attr in node.attributes() {
        let name = attr.name();
        let value = attr.value().trim();
        work.bytes += attr.value().len();
        if let Some(ns) = attr.namespace()
            && (saved || ns != XLINK || name != "href")
        {
            if !saved
                && (matches!(ns, INKSCAPE | SODIPODI)
                    || ns == "http://www.w3.org/XML/1998/namespace"
                        && matches!(name, "space" | "lang"))
            {
                continue;
            }
            return Err(error(node, "Unexpected namespaced attribute."));
        }
        if !saved
            && (name.starts_with("data-")
                || name.starts_with("aria-")
                || matches!(
                    name,
                    "version" | "baseProfile" | "class" | "role" | "focusable"
                ))
        {
            continue;
        }
        if name == "style" && !saved {
            for declaration in value.split(';').filter(|d| !d.trim().is_empty()) {
                let (property, val) = declaration
                    .split_once(':')
                    .ok_or_else(|| error(node, "Malformed inline style."))?;
                if !presentation(property.trim()) {
                    return Err(error(
                        node,
                        &format!(
                            "Unsupported style '{}'. Expand the effect into paths.",
                            property.trim()
                        ),
                    ));
                }
                attribute(node, property.trim(), val.trim(), false, ids, work)?;
            }
        } else {
            attribute(node, name, value, saved, ids, work)?;
        }
    }
    Ok(())
}

fn presentation(name: &str) -> bool {
    matches!(
        name,
        "fill"
            | "stroke"
            | "color"
            | "stop-color"
            | "clip-path"
            | "fill-rule"
            | "clip-rule"
            | "opacity"
            | "fill-opacity"
            | "stroke-opacity"
            | "stop-opacity"
            | "stroke-width"
            | "stroke-dasharray"
            | "stroke-dashoffset"
            | "stroke-linejoin"
            | "stroke-linecap"
            | "stroke-miterlimit"
            | "paint-order"
            | "shape-rendering"
            | "color-interpolation"
            | "display"
            | "visibility"
    )
}

fn paint_link(
    node: Node<'_, '_>,
    key: &str,
    value: &str,
    saved: bool,
    ids: &HashMap<&str, NodeId>,
) -> Result<Option<NodeId>> {
    if value == "none"
        || (key != "clip-path"
            && (hex_color(value)
                || (!saved
                    && (matches!(value, "currentColor" | "inherit")
                        || value.parse::<svgtypes::Color>().is_ok()))))
    {
        return Ok(None);
    }
    // Source accepts quoted url('#id') too. The canonical writer only emits
    // url(#id), so require that exact form before rewriting instance-local IDs.
    let id = if saved {
        value
            .strip_prefix("url(#")
            .and_then(|id| id.strip_suffix(')'))
    } else {
        svgtypes::FuncIRI::from_str(value).ok().map(|iri| iri.0)
    }
    .ok_or_else(|| error(node, "Use a colour or a local SVG paint or clip reference."))?;
    let target = ids
        .get(id)
        .and_then(|id| node.document().get_node(*id))
        .ok_or_else(|| error(node, "Missing local paint or clip reference."))?;
    match (key, target.tag_name().name()) {
        ("clip-path", "clipPath") | ("fill" | "stroke", "linearGradient" | "radialGradient") => {
            Ok(Some(target.id()))
        }
        _ => Err(error(
            node,
            "Reference points to the wrong kind of SVG definition.",
        )),
    }
}

fn attribute(
    node: Node<'_, '_>,
    key: &str,
    value: &str,
    saved: bool,
    ids: &HashMap<&str, NodeId>,
    work: &mut Work,
) -> Result<()> {
    let bad = || error(node, &format!("Invalid or unsupported '{key}' attribute."));
    match key {
        "id" => {}
        "href"
            if !saved
                && matches!(
                    node.tag_name().name(),
                    "use" | "linearGradient" | "radialGradient"
                ) =>
        {
            let id = value
                .strip_prefix('#')
                .ok_or_else(|| error(node, "Only local #id references are allowed."))?;
            work.references.push(
                *ids.get(id)
                    .ok_or_else(|| error(node, "Missing local SVG reference."))?,
            );
        }
        "clip-path" | "fill" | "stroke" | "color" | "stop-color" => {
            if let Some(link) = paint_link(node, key, value, saved, ids)? {
                work.references.push(link);
            }
        }
        "d" => {
            for segment in PathParser::from(value) {
                let segment = segment.map_err(|_| bad())?;
                if !bounded(segment) {
                    return Err(bad());
                }
                work.commands += 1;
                if work.commands > MAX_COMMANDS {
                    return Err(error(
                        node,
                        "Simplify this path to fewer than 200,000 commands.",
                    ));
                }
            }
        }
        "points" if !saved => {
            for point in NumberListParser::from(value) {
                if point.map_err(|_| bad())?.abs() > MAX_COORD {
                    return Err(bad());
                }
                work.commands += 1;
            }
            if !work.commands.is_multiple_of(2) {
                return Err(bad());
            }
            work.commands /= 2;
        }
        "viewBox" => {
            let view = value.parse::<ViewBox>().map_err(|_| bad())?;
            if view.x.abs() > MAX_COORD
                || view.y.abs() > MAX_COORD
                || NumberListParser::from(value).count() != 4
            {
                return Err(bad());
            }
            size(view.w, view.h)?;
        }
        "transform" | "gradientTransform" => {
            let t = value.parse::<Transform>().map_err(|_| bad())?;
            if [t.a, t.b, t.c, t.d, t.e, t.f]
                .iter()
                .any(|v| !v.is_finite() || v.abs() > MAX_COORD)
            {
                return Err(bad());
            }
        }
        "stroke-dasharray" if value != "none" => {
            for (i, length) in svgtypes::LengthListParser::from(value).enumerate() {
                if i >= 256 || !(0.0..=MAX_COORD).contains(&length.map_err(|_| bad())?.number) {
                    return Err(bad());
                }
            }
        }
        "x" | "y" | "cx" | "cy" | "r" | "rx" | "ry" | "x1" | "x2" | "y1" | "y2" | "fx" | "fy"
        | "width" | "height" | "offset" | "opacity" | "fill-opacity" | "stroke-opacity"
        | "stop-opacity" | "stroke-width" | "stroke-miterlimit" | "stroke-dashoffset" => {
            let v = value.parse::<Length>().map_err(|_| bad())?;
            if !v.number.is_finite() || v.number.abs() > MAX_COORD {
                return Err(bad());
            }
        }
        "preserveAspectRatio" => {
            value.parse::<svgtypes::AspectRatio>().map_err(|_| bad())?;
        }
        "gradientUnits" | "clipPathUnits"
            if matches!(value, "objectBoundingBox" | "userSpaceOnUse") => {}
        "spreadMethod" if matches!(value, "reflect" | "repeat" | "pad") => {}
        "overflow" if matches!(value, "visible" | "hidden" | "auto" | "scroll") => {}
        _ if presentation(key)
            && value
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b' ') => {}
        "filter" | "mask" if !saved && value == "none" => {}
        "filter" | "mask" => return Err(error(node, "Expand effects and masks into paths.")),
        _ => return Err(bad()),
    }
    Ok(())
}

fn bounded(segment: svgtypes::PathSegment) -> bool {
    use svgtypes::PathSegment::*;
    let pair = |x: f64, y: f64| x.abs() <= MAX_COORD && y.abs() <= MAX_COORD;
    match segment {
        MoveTo { x, y, .. } | LineTo { x, y, .. } | SmoothQuadratic { x, y, .. } => pair(x, y),
        HorizontalLineTo { x, .. } => x.abs() <= MAX_COORD,
        VerticalLineTo { y, .. } => y.abs() <= MAX_COORD,
        CurveTo {
            x1,
            y1,
            x2,
            y2,
            x,
            y,
            ..
        } => pair(x1, y1) && pair(x2, y2) && pair(x, y),
        SmoothCurveTo { x2, y2, x, y, .. } => pair(x2, y2) && pair(x, y),
        Quadratic { x1, y1, x, y, .. } => pair(x1, y1) && pair(x, y),
        EllipticalArc {
            rx,
            ry,
            x_axis_rotation,
            x,
            y,
            ..
        } => pair(rx, ry) && pair(x, y) && x_axis_rotation.abs() <= MAX_COORD,
        ClosePath { .. } => true,
    }
}
