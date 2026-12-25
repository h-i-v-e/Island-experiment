//! Splayed masonry reveals, a closed oak door, and a corbelled gallery.
use super::{Builder, DOOR_RECESS, Facet, Plan, Ring, SIDES, Slot, half_width, profile};
use crate::OpeningDimensions;

const SHOULDER: f32 = 2.5;

pub(super) fn generate(b: &mut Builder, plan: &Plan<'_>, level: u8) {
    let r = plan.r;
    let foot = Ring(plan.foot, -r.foundation.burial_depth);
    let shoulder = Ring(plan.shaft, SHOULDER);
    let neck = Ring(plan.tower.neck_radius, r.wall_height - 0.66);
    let slope = (neck.0 - shoulder.0) / (neck.1 - shoulder.1);
    let window = r.opening_defaults.window;
    let tier = (neck.1 - SHOULDER) * 0.5;

    for i in 0..SIDES {
        let face = Facet::new(i, SIDES);
        if level == 2 {
            face.band(b, Slot::Wall, foot, shoulder);
            wall(b, face, Slot::Wall, shoulder, neck, 0.);
        } else {
            plinth(b, face, plan, i == 0);
        }

        if i == 0 {
            let portal = Opening::new(face, shoulder, 0., r.opening_defaults.door, DOOR_RECESS);
            portal.door(b, plan, level);
        } else if i % 3 == 0 {
            let low = Ring(plan.shaft, 0.55);
            Opening::new(face, shoulder, 0., window, r.wall_thickness)
                .window(b, low, shoulder, level);
        } else if level < 2 {
            wall(b, face, Slot::Wall, Ring(plan.shaft, 0.55), shoulder, 0.);
        }

        // Each successive flight turns a facet. Leave uninterrupted masonry
        // between openings, particularly under the gallery brackets.
        if i % 3 == 2 {
            if level < 2 {
                wall(b, face, Slot::Wall, shoulder, neck, 0.);
            }
        } else {
            let centre = SHOULDER + tier * (0.5 + f32::from(i % 3));
            let window = OpeningDimensions {
                sill: centre - window.height / 2.,
                ..window
            };
            Opening::new(face, shoulder, slope, window, r.wall_thickness)
                .window(b, shoulder, neck, level);
        }
    }
    gallery(b, plan, neck, level);
}

fn plinth(b: &mut Builder, face: Facet, plan: &Plan<'_>, entrance: bool) {
    let foot = Ring(plan.foot, -plan.r.foundation.burial_depth);
    let ground = Ring(plan.foot, 0.);
    wall(b, face, Slot::Wall, foot, ground, 0.);
    let gap = if entrance {
        plan.r.opening_defaults.door.width / 2.
    } else {
        0.
    };
    for (slot, low, high) in [
        (Slot::Wall, ground, Ring(plan.foot, 0.4)),
        (Slot::Trim, Ring(plan.foot, 0.4), Ring(plan.foot, 0.46)),
        (Slot::Trim, Ring(plan.foot, 0.46), Ring(plan.shaft, 0.55)),
    ] {
        wall(b, face, slot, low, high, gap);
    }
}

fn gallery(b: &mut Builder, plan: &Plan<'_>, neck: Ring, level: u8) {
    let r = plan.tower.gallery_radius;
    let z = plan.r.wall_height;
    let slab = Ring(r, z - plan.r.floor_thickness);
    if level == 0 {
        let collar = neck.0 + 0.09;
        profile(
            b,
            Slot::Trim,
            SIDES,
            &[
                neck,
                Ring(collar, z - 0.59),
                Ring(collar, z - 0.49),
                Ring(collar - 0.05, z - 0.46),
                Ring(r - 0.09, slab.1 - 0.08),
                Ring(r - 0.09, slab.1),
                slab,
            ],
        );
    } else {
        profile(b, Slot::Trim, SIDES, &[neck, slab]);
    }
    profile(b, Slot::Trim, SIDES, &[slab, Ring(r, z)]);
    super::lid(b, Slot::Wall, SIDES, Ring(r, z), z);
}

/// Split a stone course around a genuine opening. The left and right strips
/// stay aligned to the same texture coordinates as the lintel and sill.
fn wall(b: &mut Builder, face: Facet, slot: Slot, low: Ring, high: Ring, gap: f32) {
    let left = half_width(low.0, SIDES);
    let right = half_width(high.0, SIDES);
    let mut strip = |x: [f32; 4]| {
        let p = [
            face.point(x[0], low),
            face.point(x[1], low),
            face.point(x[2], high),
            face.point(x[3], high),
        ];
        b.quad(
            slot,
            p,
            std::array::from_fn(|i| [x[i] * 0.5, p[i][2] * 0.5]),
        );
    };
    if gap > 0. {
        strip([-left, -gap, -gap, -right]);
        strip([gap, left, right, gap]);
    } else {
        strip([-left, left, right, -right]);
    }
}

struct Opening {
    face: Facet,
    half: f32,
    sill: Ring,
    lintel: Ring,
    back: f32,
}

impl Opening {
    fn new(
        face: Facet,
        origin: Ring,
        slope: f32,
        dimensions: OpeningDimensions,
        depth: f32,
    ) -> Self {
        let ring = |z| Ring(origin.0 + slope * (z - origin.1), z);
        let sill = ring(dimensions.sill);
        let lintel = ring(dimensions.sill + dimensions.height);
        Self {
            face,
            half: dimensions.width / 2.,
            sill,
            lintel,
            back: lintel.0 - depth,
        }
    }

    fn panel(&self, b: &mut Builder, slot: Slot, low: Ring, high: Ring) {
        let point = |x, edge| self.face.point(x, edge);
        b.face(
            slot,
            [
                point(-self.half, low),
                point(self.half, low),
                point(self.half, high),
                point(-self.half, high),
            ],
        );
    }

    fn window(&self, b: &mut Builder, bottom: Ring, top: Ring, level: u8) {
        if level == 2 {
            self.proxy(b, Slot::Interior, self.sill, self.lintel);
            return;
        }
        wall(b, self.face, Slot::Wall, bottom, self.sill, 0.);
        wall(b, self.face, Slot::Wall, self.sill, self.lintel, self.half);
        wall(b, self.face, Slot::Wall, self.lintel, top, 0.);
        self.reveal(b, Slot::Interior, self.sill, Slot::Trim);

        let x = self.half;
        let lower = self.sill;
        let upper = self.lintel;
        self.face.block(
            b,
            Slot::Trim,
            [-x - 0.11, x + 0.11],
            [lower.0 - 0.04, lower.0 + 0.1],
            [lower.1 - 0.10, lower.1],
        );
        if level == 0 {
            self.face.block(
                b,
                Slot::Trim,
                [-x - 0.11, x + 0.11],
                [upper.0 - 0.1, upper.0 + 0.055],
                [upper.1, upper.1 + 0.15],
            );
            let rail = lower.1.midpoint(upper.1);
            let glass = upper.0 - 0.085;
            self.face.block(
                b,
                Slot::Trim,
                [-0.016, 0.016],
                [glass - 0.045, glass],
                [lower.1, upper.1],
            );
            self.face.block(
                b,
                Slot::Trim,
                [-x, x],
                [glass - 0.05, glass + 0.005],
                [rail - 0.022, rail + 0.022],
            );
        }
    }

    /// At distance the dark face alone reads as a recessed opening. It sits
    /// just proud of the continuous low-detail shaft, following its taper.
    fn proxy(&self, b: &mut Builder, slot: Slot, low: Ring, high: Ring) {
        self.panel(
            b,
            slot,
            Ring(low.0 + 0.014, low.1),
            Ring(high.0 + 0.014, high.1),
        );
    }

    fn reveal(&self, b: &mut Builder, slot: Slot, threshold: Ring, lining: Slot) {
        let back_low = Ring(self.back, threshold.1);
        let back_high = Ring(self.back, self.lintel.1);
        self.panel(b, slot, back_low, back_high);
        self.panel(b, lining, threshold, back_low);
        self.panel(b, lining, back_high, self.lintel);
        for x in [-self.half, self.half] {
            let mut jamb =
                [back_low, threshold, self.lintel, back_high].map(|p| self.face.point(x, p));
            if x < 0. {
                jamb.reverse();
            }
            b.face(lining, jamb);
        }
    }

    fn door(&self, b: &mut Builder, plan: &Plan<'_>, level: u8) {
        let r = plan.shaft;
        let h = self.lintel.1;
        let x = self.half;
        if level == 2 {
            let radius = |z| {
                plan.foot
                    + (r - plan.foot) * (z + plan.r.foundation.burial_depth)
                        / (SHOULDER + plan.r.foundation.burial_depth)
            };
            self.proxy(b, Slot::Door, Ring(radius(0.), 0.), Ring(radius(h), h));
            return;
        }
        wall(b, self.face, Slot::Wall, Ring(r, 0.55), self.lintel, x);
        wall(b, self.face, Slot::Wall, self.lintel, Ring(r, SHOULDER), 0.);
        self.reveal(b, Slot::Door, self.sill, Slot::Wall);
        self.panel(b, Slot::Trim, Ring(plan.foot, 0.), self.sill);

        // Dressed jambs step out over the plinth. Their darker joints, the
        // batten lines and two strap hinges are only needed at walking range.
        let courses: u8 = if level == 0 { 6 } else { 1 };
        for i in 0..courses {
            let low = h * f32::from(i) / f32::from(courses);
            let upper = h * f32::from(i + 1) / f32::from(courses);
            let end = if low < 0.55 {
                plan.foot + 0.03
            } else {
                r + 0.075
            };
            for span in [[-x - 0.125, -x], [x, x + 0.125]] {
                self.face
                    .block(b, Slot::Trim, span, [r - 0.015, end], [low, upper - 0.009]);
            }
        }
        self.face.block(
            b,
            Slot::Trim,
            [-x - 0.14, x + 0.14],
            [r - 0.035, r + 0.095],
            [h, h + 0.2],
        );
        if level == 0 {
            self.face.block(
                b,
                Slot::Trim,
                [-0.105, 0.105],
                [r + 0.085, r + 0.13],
                [h - 0.038, h + 0.245],
            );
            self.joinery(b);
        }
    }

    fn joinery(&self, b: &mut Builder) {
        let x = self.half;
        let r = self.back;
        let h = self.lintel.1;
        for i in 1..7_u8 {
            let line = x * (2. * f32::from(i) / 7. - 1.);
            self.face.block(
                b,
                Slot::Interior,
                [line - 0.005, line + 0.005],
                [r - 0.005, r + 0.006],
                [0.01, h - 0.01],
            );
        }
        for z in [0.38, h - 0.38] {
            self.face.block(
                b,
                Slot::Interior,
                [-x, x * 0.36],
                [r + 0.004, r + 0.03],
                [z - 0.038, z + 0.038],
            );
            for bolt in [-0.84, -0.33, 0.2] {
                let cx = x * bolt;
                self.face.block(
                    b,
                    Slot::Hardware,
                    [cx - 0.014, cx + 0.014],
                    [r + 0.029, r + 0.041],
                    [z - 0.014, z + 0.014],
                );
            }
        }
        self.face.block(
            b,
            Slot::Interior,
            [x - 0.2, x - 0.085],
            [r, r + 0.026],
            [0.89, 1.1],
        );
        self.face.block(
            b,
            Slot::Hardware,
            [x - 0.18, x - 0.105],
            [r + 0.025, r + 0.1],
            [0.98, 1.055],
        );
    }
}
