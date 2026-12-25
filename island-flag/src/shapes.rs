//! Layer-local geometry. The caller validates the paints and clips each panel.
use crate::{CrossKind, Direction, Shape};
use std::fmt::Write;

pub(crate) fn paint(out: &mut String, shape: &Shape, colors: &[&str], w: f64, h: f64) {
    let panel = Panel { w, h };
    match shape {
        Shape::Field => panel.field(out, colors[0]),
        Shape::Disc => {
            let (x, y, r) = (w / 2., h / 2., w.min(h) / 2.);
            write!(
                out,
                r#"<circle cx="{x}" cy="{y}" r="{r}" fill="{}"/>"#,
                colors[0]
            )
            .unwrap();
        }
        Shape::Bands { direction, weights } => panel.bands(out, colors, *direction, weights),
        Shape::Check {
            columns,
            rows,
            diamond,
        } => panel.checks(out, colors, *columns, *rows, *diamond),
        Shape::Cross {
            variant,
            thickness,
            offset,
            border,
        } => {
            panel.cross(out, colors, *variant, *thickness, *offset, *border);
        }
        _ => unreachable!("Composite and imported layers are handled by the SVG writer"),
    }
}

struct Panel {
    w: f64,
    h: f64,
}

impl Panel {
    fn field(&self, out: &mut String, paint: &str) {
        write!(
            out,
            r#"<rect width="{}" height="{}" fill="{paint}"/>"#,
            self.w, self.h
        )
        .unwrap();
    }

    fn bands(&self, out: &mut String, colors: &[&str], direction: Direction, weights: &[u16]) {
        let total = weights.iter().copied().map(u32::from).sum::<u32>();
        let mut sum = 0;
        self.field(out, colors[0]);

        // Each new colour covers the remainder. Adjacent stripes cannot leave
        // a transparent hairline at a fractional pixel boundary.
        for (i, &weight) in weights.iter().enumerate() {
            let color = colors[i % colors.len()];
            if i > 0 && color != colors[(i - 1) % colors.len()] {
                let fraction = f64::from(sum) / f64::from(total);
                self.band_after(out, direction, fraction, color);
            }
            sum += u32::from(weight);
        }
    }

    fn band_after(&self, out: &mut String, direction: Direction, t: f64, color: &str) {
        let Self { w, h } = *self;
        write!(out, r#"<path fill="{color}" d=""#).unwrap();
        match direction {
            Direction::Horizontal => write!(out, "M0 {}H{w}V{h}H0Z", t * h),
            Direction::Vertical => write!(out, "M{} 0H{w}V{h}H{}Z", t * w, t * w),
            // Normalise the projection onto a line perpendicular to the
            // diagonal. At t = 1/2 the boundary joins opposite corners.
            Direction::Diagonal => write!(
                out,
                "M{w} {}L{} 0H{}V{}H{w}Z",
                2. * t * h,
                (1. - 2. * t) * w,
                -w,
                2. * h
            ),
            Direction::Reverse => write!(
                out,
                "M0 {}L{} 0H{}V{}H0Z",
                2. * t * h,
                2. * t * w,
                2. * w,
                2. * h
            ),
        }
        .unwrap();
        out.push_str("\"/>");
    }

    fn checks(&self, out: &mut String, colors: &[&str], columns: u16, rows: u16, diamond: bool) {
        self.field(out, colors[0]);
        if colors.len() == 1 {
            return;
        }
        let (dx, dy) = (self.w / f64::from(columns), self.h / f64::from(rows));
        write!(out, r#"<g transform="scale({dx} {dy})">"#).unwrap();
        for row in 0..rows {
            for col in 0..columns {
                let index = usize::from(col) + usize::from(row);
                if diamond {
                    let color = colors[1 + index % (colors.len() - 1)];
                    write!(
                        out,
                        r#"<path fill="{color}" d="M{col}.5 {row}l.5 .5-.5 .5-.5-.5Z"/>"#
                    )
                    .unwrap();
                } else {
                    let color = colors[index % colors.len()];
                    if color != colors[0] {
                        write!(out, r#"<path fill="{color}" d="M{col} {row}h1v1h-1Z"/>"#).unwrap();
                    }
                }
            }
        }
        out.push_str("</g>");
    }

    fn cross(
        &self,
        out: &mut String,
        colors: &[&str],
        variant: CrossKind,
        thickness: f64,
        offset: f64,
        border: f64,
    ) {
        let Self { w, h } = *self;
        let unit = w.min(h);
        let (x, y) = (offset * w, h / 2.);
        let width = unit * thickness;
        let (path, filled) = match variant {
            CrossKind::Upright => (format!("M{x} 0V{h}M0 {y}H{w}"), false),
            CrossKind::Saltire => (format!("M0 0L{x} {y} {w} {h}M0 {h}L{x} {y} {w} 0"), false),
            CrossKind::Greek => (
                straight_cross(x, y, unit * 0.42, unit * 0.42, unit * 0.42, width),
                false,
            ),
            CrossKind::Latin => (
                straight_cross(
                    x,
                    y - unit * 0.13,
                    unit * 0.28,
                    unit * 0.29,
                    unit * 0.55,
                    width,
                ),
                false,
            ),
            CrossKind::Maltese => (maltese(x, y, unit, width), true),
            CrossKind::Burgundy => (burgundy(x, y, w, width), true),
        };

        // Paint the entire edging first, so it never cuts across the intersection.
        out.push_str(r#"<g stroke-linecap="square" stroke-linejoin="round">"#);
        let stroke = if filled { 0. } else { width };
        if border > 0. && colors.len() > 1 {
            stroke_path(out, &path, colors[1], stroke + 2. * border * unit);
        }
        if filled {
            write!(out, r#"<path d="{path}" fill="{}"/>"#, colors[0]).unwrap();
        } else {
            stroke_path(out, &path, colors[0], width);
        }
        out.push_str("</g>");
    }
}

fn stroke_path(out: &mut String, path: &str, paint: &str, width: f64) {
    write!(
        out,
        r#"<path d="{path}" fill="none" stroke="{paint}" stroke-width="{width}"/>"#
    )
    .unwrap();
}

fn straight_cross(x: f64, y: f64, arm: f64, top: f64, bottom: f64, width: f64) -> String {
    // Square caps extend half a stroke beyond each endpoint.
    let inset = |length: f64| (length - width / 2.).max(0.);
    format!(
        "M{x} {}V{}M{} {y}H{}",
        y - inset(top),
        y + inset(bottom),
        x - inset(arm),
        x + inset(arm)
    )
}

fn maltese(x: f64, y: f64, unit: f64, width: f64) -> String {
    let neck = (width * 0.13).min(unit * 0.08);
    let tip = (width * 1.08).clamp(unit * 0.11, unit * 0.32);
    let arm = [
        (-neck, -neck),
        (-tip, -0.43 * unit),
        (0., -0.26 * unit),
        (tip, -0.43 * unit),
    ];
    let mut path = String::from("M");
    for (cos, sin) in [(1., 0.), (0., 1.), (-1., 0.), (0., -1.)] {
        for (u, v) in arm {
            write!(path, "{} {} ", x + cos * u - sin * v, y + sin * u + cos * v).unwrap();
        }
    }
    path.push('Z');
    path
}

fn burgundy(x: f64, y: f64, w: f64, width: f64) -> String {
    let mut path = String::new();
    for dx in [-x, w - x] {
        for dy in [-y, y] {
            ragged_arm(&mut path, x, y, dx, dy, width / 2.);
        }
    }
    path
}

// Each beam has paired, outward-pointing, pollarded branches. Work along
// the beam and its normal, keeping the log width constant on long flags.
fn ragged_arm(path: &mut String, x: f64, y: f64, dx: f64, dy: f64, radius: f64) {
    let len = dx.hypot(dy);
    let (cos, sin) = (dx / len, dy / len);
    let count = (len / (3. * radius)).floor().clamp(2., 6.) as usize;
    let step = len / (count + 1) as f64;
    let twig = radius.min(step * 0.45);
    path.push('M');
    let mut point = |u: f64, v: f64| {
        write!(
            path,
            "{:.5} {:.5} ",
            x + cos * u - sin * v,
            y + sin * u + cos * v
        )
        .unwrap();
    };
    point(-radius, -radius);
    for i in 1..=count {
        let knot = i as f64 * step;
        point(knot - twig, -radius);
        point(knot, -radius - twig);
        point(knot + twig, -radius - twig);
        point(knot, -radius);
    }
    point(len + radius, -radius);
    point(len + radius, radius);
    for i in (1..=count).rev() {
        let knot = i as f64 * step;
        point(knot, radius);
        point(knot + twig, radius + twig);
        point(knot, radius + twig);
        point(knot - twig, radius);
    }
    point(-radius, radius);
    path.push('Z');
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Design, Layer, Layout, render};
    use resvg::tiny_skia::Pixmap;

    fn image(shape: Shape) -> Pixmap {
        let design = Design {
            layers: vec![Layer::new("test", shape, &["#FF0000", "#00FF00"])],
            ..Design::default()
        };
        render(&design, Layout::Explorer)
            .unwrap()
            .pixmap(360, 200)
            .unwrap()
    }

    fn cross(variant: CrossKind) -> Pixmap {
        image(Shape::Cross {
            variant,
            offset: 0.5,
            thickness: 0.17,
            border: 0.025,
        })
    }

    #[test]
    fn weighted_bands_have_no_seams() {
        for direction in [
            Direction::Horizontal,
            Direction::Vertical,
            Direction::Diagonal,
            Direction::Reverse,
        ] {
            let flag = image(Shape::Bands {
                direction,
                weights: vec![1, 1, 2, 1, 1],
            });
            assert!(flag.pixels().iter().all(|p| p.alpha() == 255));
            for (i, red) in [255, 0, 255, 255, 0, 255].into_iter().enumerate() {
                let x = i as u32 * 60 + 30;
                let y = x * 200 / 360;
                let sample_x = if direction == Direction::Diagonal {
                    359 - x
                } else {
                    x
                };
                assert_eq!(flag.pixel(sample_x, y).unwrap().red(), red);
            }
        }
    }

    #[test]
    fn crosses_have_an_unbroken_centre_and_distinct_tips() {
        for variant in [
            CrossKind::Upright,
            CrossKind::Greek,
            CrossKind::Latin,
            CrossKind::Saltire,
            CrossKind::Burgundy,
            CrossKind::Maltese,
        ] {
            assert_eq!(
                cross(variant).pixel(180, 100).unwrap().red(),
                255,
                "{variant:?}"
            );
        }
        let greek = cross(CrossKind::Greek);
        assert_eq!(greek.pixel(180, 13).unwrap().green(), 255);
        assert_eq!(greek.pixel(180, 5).unwrap().alpha(), 0);
        let maltese = cross(CrossKind::Maltese);
        assert_eq!(maltese.pixel(180, 23).unwrap().alpha(), 0);
        assert_eq!(maltese.pixel(210, 23).unwrap().red(), 255);
        let ragged = cross(CrossKind::Burgundy);
        let straight = cross(CrossKind::Saltire);
        let area = |image: &Pixmap| image.pixels().iter().filter(|p| p.red() == 255).count();
        assert!(area(&ragged) > area(&straight));
    }

    #[test]
    fn checkers_and_lozenges_tile_the_panel() {
        for diamond in [true, false] {
            let flag = image(Shape::Check {
                columns: 6,
                rows: 4,
                diamond,
            });
            assert!(flag.pixels().iter().all(|p| p.alpha() == 255));
            assert_eq!(flag.pixel(4, 4).unwrap().red(), 255);
            assert_eq!(flag.pixel(30, 25).unwrap().green() == 255, diamond);
            assert_eq!(flag.pixel(90, 25).unwrap().green(), 255);
        }
    }
}
