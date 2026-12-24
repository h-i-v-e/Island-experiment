//! Bounded roof relief. Every band is cut around the complete chimney shaft.
use super::{Builder, RoofSection, chimney};
use crate::{BuildingRecipe, MaterialSlot, RoofCovering};

// The authored roof depth includes the timber deck. Keep the tile outline and
// pitch fixed and set the boards back to form a small projecting drip edge.
pub(crate) const SLATE: f32 = 0.008;
pub(crate) const DRIP: f32 = 0.025;

fn deck_bounds(r: &BuildingRecipe) -> [f32; 2] {
    let overhang = (r.roof.overhang - DRIP).max(0.);
    [r.width * 0.5 + overhang, r.depth * 0.5 + overhang]
}

pub(super) fn timber_edge(
    b: &mut Builder,
    r: &BuildingRecipe,
    s: RoofSection,
    mut p: [[f32; 3]; 4],
) {
    // Start at the lower edge, retaining the outward winding on both slopes.
    if p[0][2] > p[3][2] {
        p.rotate_left(2);
    }
    let [a, c, top_c, top_a] = p;
    let board_height = s.thickness - SLATE;
    let raise = |[x, y, z]: [f32; 3]| [x, y, z + board_height];
    let lip = [raise(a), raise(c), top_c, top_a];
    b.quad(MaterialSlot::Roof, lip, s.face_uvs(lip));

    let [w, d] = deck_bounds(r);
    let [start, end] = [a, c].map(|[x, y, _]| {
        let x = x.clamp(-w, w);
        [x, y.clamp(-d, d), s.height(x)]
    });
    if r.roof.overhang > 0. {
        let reveal = [lip[0], raise(start), raise(end), lip[1]];
        b.quad(
            MaterialSlot::Roof,
            reveal,
            reveal.map(|[x, y, _]| s.uv(x, y)),
        );
    }
    fascia(b, [start, end], board_height);
}

pub(crate) fn fascia(b: &mut Builder, [start, end]: [[f32; 3]; 2], height: f32) {
    let raise = |[x, y, z]: [f32; 3]| [x, y, z + height];
    b.face(MaterialSlot::Fascia, [start, end, raise(end), raise(start)]);
}

pub(super) fn timber_underside(
    b: &mut Builder,
    r: &BuildingRecipe,
    s: RoofSection,
    min: [f32; 2],
    max: [f32; 2],
    detailed: bool,
) {
    let clip = |[w, d]: [f32; 2]| {
        let a = [min[0].max(-w), min[1].max(-d)];
        let c = [max[0].min(w), max[1].min(d)];
        (a[0] < c[0] && a[1] < c[1]).then_some((a, c))
    };
    if detailed && let Some((a, c)) = clip([r.width * 0.5, r.depth * 0.5]) {
        super::roof_soffit(b, s, a, c, MaterialSlot::Interior);
    }
    if let Some((a, c)) = clip(deck_bounds(r)) {
        for (lo, hi) in super::roof_soffit_cells(r, a, c) {
            super::roof_soffit(b, s, lo, hi, MaterialSlot::Fascia);
        }
    }
}

/// Keep the bounded relief on an integer multiple of the material courses.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub(super) fn course_spacing(length: f32, pitch: f32) -> (f32, u16) {
    let pitch = pitch * (length / (128. * pitch)).ceil().max(1.);
    (pitch, (length / pitch).ceil().clamp(1., 128.) as u16)
}

/// Slate course lips provide depth while the material supplies individual joints.
pub(super) fn courses(b: &mut Builder, recipe: &BuildingRecipe, section: RoofSection, pitch: f32) {
    let length = (section.x[1] - section.x[0]) * (1. + section.slope().powi(2)).sqrt();
    match recipe.roof.covering {
        RoofCovering::Slate => {}
        RoofCovering::StandingSeam | RoofCovering::Thatch => return,
    }
    let (pitch, count) = course_spacing(length, pitch);
    let step = pitch / (1. + section.slope().powi(2)).sqrt();
    let lip = recipe.roof.detail_height();
    for index in 0..count {
        let near = f32::from(index) * step;
        let far = f32::from(index + 1) * step;
        let (x0, x1) = if section.flip_u {
            ((section.x[1] - far).max(section.x[0]), section.x[1] - near)
        } else {
            (section.x[0] + near, (section.x[0] + far).min(section.x[1]))
        };
        if x1 - x0 <= 0.00001 {
            continue;
        }
        // Keep the final partial course's original gradient at the ridge.
        let high_relief = lip - (lip - 0.002) * ((x1 - x0) / step);
        let relief = if section.flip_u {
            [high_relief, lip]
        } else {
            [lip, high_relief]
        };
        band(b, recipe, section, [x0, x1], relief);
    }
}

fn band(b: &mut Builder, recipe: &BuildingRecipe, s: RoofSection, x: [f32; 2], relief: [f32; 2]) {
    for (min, max) in chimney::roof_cells(recipe, [x[0], -s.depth], [x[1], s.depth]) {
        let height =
            |point: f32| relief[0] + (relief[1] - relief[0]) * (point - x[0]) / (x[1] - x[0]);
        wedge(b, s, min, max, [height(min[0]), height(max[0])]);
    }
}

fn wedge(b: &mut Builder, s: RoofSection, min: [f32; 2], max: [f32; 2], relief: [f32; 2]) {
    let [x0, y0] = min;
    let [x1, y1] = max;
    let z0 = s.height(x0) + s.thickness;
    let z1 = s.height(x1) + s.thickness;
    let h0 = z0 + relief[0];
    let h1 = z1 + relief[1];
    for p in [
        [[x0, y0, h0], [x1, y0, h1], [x1, y1, h1], [x0, y1, h0]],
        [[x0, y0, z0], [x1, y0, z1], [x1, y0, h1], [x0, y0, h0]],
        [[x1, y1, z1], [x0, y1, z0], [x0, y1, h0], [x1, y1, h1]],
        [[x0, y1, z0], [x0, y0, z0], [x0, y0, h0], [x0, y1, h0]],
        [[x1, y0, z1], [x1, y1, z1], [x1, y1, h1], [x1, y0, h1]],
    ] {
        b.quad(MaterialSlot::Roof, p, s.face_uvs(p));
    }
}
