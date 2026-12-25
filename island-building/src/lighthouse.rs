//! A sealed stone daymark on the end of the breakwater. The lantern alone is
//! glazed, so a runtime can illuminate it without lighting the lower windows.
use std::{borrow::Cow, f32::consts::PI, path::Path};

use serde::{Deserialize, Serialize};

use crate::{
    BuildingError, BuildingLod, BuildingPrototype, BuildingRecipe, MaterialSlot as Slot,
    RoofCovering, WallStyle, collision::BoxCollider, geometry::Builder, layout::BuildingLayout,
};

mod atlas;
mod lantern;
mod shell;

const SIDES: u8 = 12;
const DOOR_RECESS: f32 = 0.12;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LighthouseRecipe {
    /// Distances from the axis to the flat faces, in metres.
    pub neck_radius: f32,
    pub gallery_radius: f32,
    pub rail_height: f32,
}

impl BuildingRecipe {
    #[must_use]
    pub fn harbour_lighthouse() -> Self {
        serde_json::from_str(include_str!("../recipes/harbour-lighthouse.json"))
            .expect("embedded harbour lighthouse")
    }
}

impl LighthouseRecipe {
    pub(super) fn validate(self, r: &BuildingRecipe) -> Result<(), BuildingError> {
        if r.church.is_some()
            || r.warehouse.is_some()
            || r.palladian.is_some()
            || r.storeys != 1
            || r.chimney.is_some()
            || !r.extensions.is_empty()
            || !r.partitions.is_empty()
            || !r.openings.is_empty()
            || r.opening_generation.is_some()
            || r.foundation.stairs
            || r.walls.style != WallStyle::Plain
            || r.roof.kind != crate::RoofKind::Hip
            || r.roof.covering != RoofCovering::StandingSeam
        {
            return Err(BuildingError::new(
                "lighthouse",
                "A lighthouse needs a closed shell with a metal roof, no exterior steps, extra openings or rooms.",
            ));
        }
        let plan = Plan::new(r, self);
        let door = r.opening_defaults.door;
        let window = r.opening_defaults.window;
        let fits = (r.width - r.depth).abs() < 0.001
            && (5.2..=8.).contains(&r.width)
            && (8.5..=15.).contains(&r.wall_height)
            && (0.24..=0.6).contains(&r.wall_thickness)
            && r.floor_thickness <= 0.30
            && (1.7..=plan.shaft - 0.3).contains(&self.neck_radius)
            && (self.neck_radius + 0.28..=plan.foot).contains(&self.gallery_radius)
            && self.gallery_radius >= 2.1
            && (0.75..=1.2).contains(&self.rail_height)
            && (0.3..=1.0).contains(&r.roof.rise)
            && (0.12..=0.4).contains(&r.roof.overhang)
            && (0.95..=(2. * half_width(plan.shaft, SIDES) - 0.29)).contains(&door.width)
            && (2.1..=2.19).contains(&door.height)
            && door.sill == 0.
            && (0.35..=(2. * half_width(self.neck_radius, SIDES) - 0.29)).contains(&window.width)
            && (0.74..=1.3).contains(&window.height)
            && (0.75..=2.34 - window.height).contains(&window.sill);
        if !fits {
            return Err(BuildingError::new(
                "lighthouse",
                "Use a circular footprint 5.2–8 m across, an 8.5–15 m gallery and narrow openings that fit the tapered facets.",
            ));
        }
        Ok(())
    }
}

struct Plan<'a> {
    r: &'a BuildingRecipe,
    tower: LighthouseRecipe,
    foot: f32,
    shaft: f32,
}

impl<'a> Plan<'a> {
    fn new(r: &'a BuildingRecipe, tower: LighthouseRecipe) -> Self {
        let foot = r.width * 0.5 * (PI / f32::from(SIDES)).cos();
        Self {
            r,
            tower,
            foot,
            shaft: foot - r.foundation.outset,
        }
    }

    fn layout(&self) -> BuildingLayout {
        let r = self.r;
        let radius = r.width * 0.5;
        BuildingLayout {
            extensions: Vec::new(),
            occupied_bounds: Vec::new(),
            storeys: 1,
            floor_heights: vec![0.],
            staircase: None,
            shared_chimneys: Vec::new(),
            church: None,
            bounds_min: [-radius, -radius, -r.foundation.burial_depth],
            bounds_max: [radius, radius, self.height()],
            footprint: [r.width, r.depth],
            room_count: 0,
            entrance: [0., DOOR_RECESS - self.shaft, 0.],
        }
    }

    fn height(&self) -> f32 {
        self.r.wall_height + 2.37 + self.r.roof.rise + self.r.roof.thickness
    }

    fn colliders(&self) -> Vec<BoxCollider> {
        // Overlapping strips approximate the footprint without solid square
        // corners that would snag someone rounding the tower on the walkway.
        let mut boxes = Vec::new();
        let gallery = self.r.wall_height;
        for (bottom, top, radius) in [
            (-self.r.foundation.burial_depth, 2.5, self.shaft),
            (
                2.5,
                gallery - 0.6,
                self.shaft.midpoint(self.tower.neck_radius),
            ),
            (gallery - 0.6, gallery, self.tower.gallery_radius),
            (gallery, self.height(), lantern::PANE_RADIUS),
        ] {
            for (x, y) in [(1., 0.43), (0.84, 0.71), (0.71, 0.84), (0.43, 1.)] {
                boxes.push(BoxCollider {
                    min: [-radius * x, -radius * y, bottom],
                    max: [radius * x, radius * y, top],
                });
            }
        }
        boxes
    }

    fn build(&self, level: u8) -> BuildingLod {
        let mut builder = Builder::default();
        shell::generate(&mut builder, self, level);
        lantern::generate(&mut builder, self, level);
        let mut lod = builder.finish();
        if level == 2 {
            lod = atlas::merge(lod);
        }
        crate::finalize::lod(&mut lod);
        lod
    }
}

pub(super) fn generate(
    r: Cow<'_, BuildingRecipe>,
    tower: LighthouseRecipe,
    base: &Path,
) -> Result<BuildingPrototype, BuildingError> {
    let plan = Plan::new(&r, tower);
    let materials = crate::materials::generate(&r, base)?;
    Ok(BuildingPrototype {
        layout: plan.layout(),
        lods: [plan.build(0), plan.build(1), plan.build(2)],
        doors: Vec::new(),
        colliders: plan.colliders(),
        support_colliders: Vec::new(),
        stair_colliders: Vec::new(),
        atlas: atlas::bake(&r),
        hash: crate::materials::prototype_hash(&r, &materials)?,
        recipe: r.into_owned(),
        materials,
    })
}

/// A section through the tower's axis, expressed as apothem and elevation.
#[derive(Clone, Copy)]
struct Ring(f32, f32);

fn half_width(radius: f32, sides: u8) -> f32 {
    radius * (PI / f32::from(sides)).tan()
}

#[derive(Clone, Copy)]
struct Facet {
    sin: f32,
    cos: f32,
    sides: u8,
}

impl Facet {
    fn new(index: u8, sides: u8) -> Self {
        let (sin, cos) = (f32::from(index) * 2. * PI / f32::from(sides)).sin_cos();
        Self { sin, cos, sides }
    }

    /// X along the face, radius measured outwards. Face zero looks south.
    fn point(self, x: f32, Ring(r, z): Ring) -> [f32; 3] {
        [x * self.cos + r * self.sin, x * self.sin - r * self.cos, z]
    }

    fn ends(self, ring: Ring) -> [[f32; 3]; 2] {
        let half = half_width(ring.0, self.sides);
        [self.point(-half, ring), self.point(half, ring)]
    }

    fn band(self, b: &mut Builder, slot: Slot, low: Ring, high: Ring) {
        let [bottom_left, bottom_right] = self.ends(low);
        let [top_left, top_right] = self.ends(high);
        b.face(slot, [bottom_left, bottom_right, top_right, top_left]);
    }

    /// A solid oriented box for joinery and ironwork.
    fn block(self, b: &mut Builder, slot: Slot, x: [f32; 2], radius: [f32; 2], height: [f32; 2]) {
        let corners = |at| {
            [
                self.point(x[0], Ring(radius[1], at)),
                self.point(x[1], Ring(radius[1], at)),
                self.point(x[1], Ring(radius[0], at)),
                self.point(x[0], Ring(radius[0], at)),
            ]
        };
        let bottom = corners(height[0]);
        let top = corners(height[1]);
        b.face(slot, top);
        b.face(slot, [bottom[3], bottom[2], bottom[1], bottom[0]]);
        for i in 0..4 {
            let j = (i + 1) % 4;
            b.face(slot, [bottom[i], bottom[j], top[j], top[i]]);
        }
    }
}

fn profile(b: &mut Builder, slot: Slot, sides: u8, rings: &[Ring]) {
    for i in 0..sides {
        let facet = Facet::new(i, sides);
        for pair in rings.windows(2) {
            facet.band(b, slot, pair[0], pair[1]);
        }
    }
}

fn lid(b: &mut Builder, slot: Slot, sides: u8, ring: Ring, apex: f32) {
    for i in 0..sides {
        let [a, c] = Facet::new(i, sides).ends(ring);
        b.triangle(
            slot,
            [a, c, [0., 0., apex]],
            [[0., 0.], [1., 0.], [0.5, 1.]],
        );
    }
}
