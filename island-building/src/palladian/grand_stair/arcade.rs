//! Three masonry bays carry the edge of a landing down to the one below.
use super::MARBLE;
use crate::{
    StaircaseLayout, collision::BoxCollider, geometry::Builder, palladian::geometry::column,
};
use std::f32::consts::PI;

const STONES: u16 = 17; // An odd number puts one keystone at the crown.

pub(super) struct LandingArcade {
    columns: [f32; 4],
    y: f32,
    base: f32,
    spring: f32,
    soffit: f32,
    cap: f32,
    rise: f32,
}

impl LandingArcade {
    pub(super) fn new(stairs: &StaircaseLayout, slab: BoxCollider, base: f32, edge: f32) -> Self {
        // Keep a player-sized route across the middle of even the shallowest turning landing.
        let cap = (stairs.landing_depth * 0.25 - 0.14).clamp(0.085, 0.32);
        let y = stairs.point(0., edge - cap, base)[1];
        let left = slab.min[0] + cap;
        let spacing = (slab.max[0] - cap - left) / 3.;
        let columns = [0., 1., 2., 3.].map(|bay| left + bay * spacing);
        let soffit = slab.min[2];
        let crown = soffit - cap * 0.95;
        let height = crown - base;
        // The first half-landing is low. Shape that arcade to its available height.
        let available_rise = if soffit - base < stairs.floor_heights[1] * 0.5 {
            height * 0.48
        } else {
            (height - 1.94).max(0.12)
        };
        let rise = (spacing * 0.5 - cap * 0.7).min(available_rise);
        Self {
            columns,
            y,
            base,
            spring: crown - rise,
            soffit,
            cap,
            rise,
        }
    }

    fn bounds(&self, left: f32, right: f32, depth: f32, low: f32, high: f32) -> BoxCollider {
        BoxCollider {
            min: [left, self.y - depth, low],
            max: [right, self.y + depth, high],
        }
    }

    fn bays(&self) -> impl Iterator<Item = ArchBay> + '_ {
        self.columns.windows(2).map(|pair| ArchBay {
            centre: pair[0].midpoint(pair[1]),
            radius: (pair[1] - pair[0]) * 0.5 - self.cap * 0.7,
            rise: self.rise,
            spring: self.spring,
        })
    }

    fn bearing(&self, x: f32) -> BoxCollider {
        let half = self.cap * 0.7;
        self.bounds(
            x - half,
            x + half,
            self.cap * 0.68,
            self.spring,
            self.soffit,
        )
    }

    pub(super) fn draw(&self, builder: &mut Builder) {
        for x in self.columns {
            column(
                builder,
                MARBLE,
                [x, self.y],
                [self.base, self.spring],
                self.cap / 1.42,
                16,
            );
            let bearing = self.bearing(x);
            builder.cube(MARBLE, bearing.min, bearing.max);
        }
        for bay in self.bays() {
            for i in 0..STONES {
                let start = f32::from(i);
                let end = f32::from(i + 1);
                let left = bay.point(start, 0.);
                let right = bay.point(end, 0.);
                // The spandrel fills the space from the curved opening to the flat slab.
                stone(
                    builder,
                    self.y,
                    self.cap * 0.68,
                    [left, right, [right[0], self.soffit], [left[0], self.soffit]],
                );

                // Project the arch stones past both faces and leave a fine joint between them.
                let start = if i == 0 { start } else { start + 0.012 };
                let end = if i + 1 == STONES { end } else { end - 0.012 };
                let key = i == STONES / 2;
                let band = if key {
                    self.cap * 0.89
                } else {
                    self.cap * 0.70
                };
                let depth = if key { self.cap } else { self.cap * 0.87 };
                stone(
                    builder,
                    self.y,
                    depth,
                    [
                        bay.point(start, -0.012),
                        bay.point(end, -0.012),
                        bay.point(end, band),
                        bay.point(start, band),
                    ],
                );
            }
        }
    }

    pub(super) fn append_colliders(&self, colliders: &mut Vec<BoxCollider>) {
        for x in self.columns {
            let radius = self.cap / 1.42;
            let foot = self.base + radius * 0.68;
            let neck = self.spring - radius * 0.82;
            for (half, low, high) in [
                (self.cap, self.base, foot),
                (radius, foot, neck),
                (self.cap, neck, self.spring),
            ] {
                colliders.push(self.bounds(x - half, x + half, half, low, high));
            }
            colliders.push(self.bearing(x));
        }
        for bay in self.bays() {
            for i in 0..STONES {
                let left = bay.point(f32::from(i), -0.012);
                let right = bay.point(f32::from(i + 1), -0.012);
                colliders.push(self.bounds(
                    left[0],
                    right[0],
                    self.cap * 0.87,
                    left[1].min(right[1]),
                    self.soffit,
                ));
            }
        }
    }
}

struct ArchBay {
    centre: f32,
    radius: f32,
    rise: f32,
    spring: f32,
}

impl ArchBay {
    fn point(&self, stone: f32, offset: f32) -> [f32; 2] {
        let (sin, cos) = (PI * stone / f32::from(STONES)).sin_cos();
        [
            self.centre - (self.radius + offset) * cos,
            self.spring + (self.rise + offset) * sin,
        ]
    }
}

/// Extrude a section in the X/Z plane. Both faces of the arcade are visible from the hall.
fn stone(builder: &mut Builder, y: f32, depth: f32, outline: [[f32; 2]; 4]) {
    let front = outline.map(|[x, z]| [x, y - depth, z]);
    let back = outline.map(|[x, z]| [x, y + depth, z]);
    builder.face(MARBLE, front);
    builder.face(MARBLE, [back[3], back[2], back[1], back[0]]);
    for i in 0..4 {
        let next = (i + 1) % 4;
        builder.face(MARBLE, [front[i], back[i], back[next], front[next]]);
    }
}
