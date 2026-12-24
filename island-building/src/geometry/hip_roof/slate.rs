//! Cut the courses in the plane of the roof, after removing the chimney shafts.
use super::Pitch;
use crate::{
    BuildingRecipe, MaterialSlot,
    collision::BoxCollider,
    geometry::{Builder, distance, roof_covering, timber_frame},
};

/// The first two corners follow the eave. The two ridge corners can coincide.
pub(crate) fn courses(
    builder: &mut Builder,
    recipe: &BuildingRecipe,
    panel: [[f32; 3]; 4],
    shafts: &[BoxCollider],
    spacing: f32,
    pitch: Pitch,
) {
    let [origin, end, ridge, _] = panel;
    let width = distance(origin, end);
    let along = [(end[0] - origin[0]) / width, (end[1] - origin[1]) / width];
    let inward = [-along[1], along[0]];
    let project =
        |[x, y]: [f32; 2], axis: [f32; 2]| (x - origin[0]) * axis[0] + (y - origin[1]) * axis[1];
    let run = project([ridge[0], ridge[1]], inward);
    let rise = ridge[2] - origin[2];
    let length = run.hypot(rise);
    let (step, count) = roof_covering::course_spacing(length, spacing);
    // Both canopy pitches start their slate widths at the pediment, even
    // though the left eave runs towards it to preserve the face winding.
    let uv = |[v, u]: [f32; 2]| {
        let along_eave = if matches!(pitch, Pitch::Canopy) && along[1] < 0. {
            width - v
        } else {
            v
        };
        [u * 0.5, along_eave * 0.5]
    };
    let point = |[v, u]: [f32; 2], relief| {
        let distance = u * run / length;
        [
            origin[0] + v * along[0] + distance * inward[0],
            origin[1] + v * along[1] + distance * inward[1],
            origin[2] + u * rise / length + relief,
        ]
    };
    for piece in super::exposed(&panel, shafts, pitch) {
        let polygon: Vec<_> = piece
            .into_iter()
            .map(|p| [project(p, along), project(p, inward) * length / run])
            .collect();
        let [first, last] = polygon
            .iter()
            .fold([length, 0_f32], |[lo, hi], p| [lo.min(p[1]), hi.max(p[1])]);
        for index in 0..count {
            let low = f32::from(index) * step;
            let high = (f32::from(index + 1) * step).min(length);
            if high <= first || low >= last || high - low < 0.0001 {
                continue;
            }
            let above = timber_frame::clip(&polygon, [0., low], [1., low], true);
            let band = timber_frame::clip(&above, [0., high], [1., high], false);
            if band.len() >= 3 {
                // A short final course still meets the adjoining plane at the ridge.
                let lip = recipe
                    .roof
                    .detail_height()
                    .min((high - low) * rise / length);
                emit_band(builder, &band, [low, high], lip, pitch, point, uv);
            }
        }
    }
}

fn emit_band(
    builder: &mut Builder,
    band: &[[f32; 2]],
    [low, high]: [f32; 2],
    lip: f32,
    pitch: Pitch,
    point: impl Fn([f32; 2], f32) -> [f32; 3],
    uv: impl Fn([f32; 2]) -> [f32; 2] + Copy,
) {
    let relief = |p: [f32; 2]| lip * ((high - p[1]) / (high - low)).clamp(0., 1.);
    for pair in band[1..].windows(2) {
        let tri = [band[0], pair[0], pair[1]];
        builder.triangle(
            MaterialSlot::Roof,
            tri.map(|p| point(p, relief(p))),
            tri.map(uv),
        );
    }
    let at_lip = |p: [f32; 2]| (p[1] - low).abs() < 0.00001;
    for (&a, &b) in band.iter().zip(band.iter().cycle().skip(1)) {
        if at_lip(a) && at_lip(b) {
            builder.quad(
                MaterialSlot::Roof,
                [point(a, 0.), point(b, 0.), point(b, lip), point(a, lip)],
                [uv([a[0], low - lip]), uv([b[0], low - lip]), uv(b), uv(a)],
            );
        } else if at_lip(a) != at_lip(b) {
            // Only the inward-facing ends of the wings border a valley.
            // The outer hips already meet another course at the same height.
            let cut = match pitch {
                Pitch::Hip => false,
                Pitch::Canopy => true,
                Pitch::Wings(_) => (point(a, 0.)[0] + point(b, 0.)[0]) * (b[1] - a[1]) < 0.,
            };
            if !cut {
                continue;
            }
            let lower = if at_lip(a) { a } else { b };
            let mut edge = uv(lower);
            edge[1] += lip * 0.5;
            builder.triangle(
                MaterialSlot::Roof,
                [point(a, 0.), point(b, 0.), point(lower, lip)],
                [uv(a), uv(b), edge],
            );
        }
    }
}
