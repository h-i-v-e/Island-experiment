//! Post-and-beam stores. Opposing goods doors share the same lifting bay.
use crate::{
    BuildingError, BuildingRecipe, Facade, MaterialSlot, OpeningKind, StairAxis, StaircaseLayout,
    WallStyle,
    collision::BoxCollider,
    geometry::{self, Builder, timber_frame::joists},
};
use serde::{Deserialize, Serialize};

pub(crate) mod quoins;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WarehouseRecipe {
    /// Exterior opening IDs. Each becomes a pair of independently hinged leaves.
    pub goods_doors: Vec<String>,
    /// Number of transverse frames, spaced half a bay from each gable.
    pub frame_count: u8,
    pub post_width: f32,
    pub beam_depth: f32,
}

impl WarehouseRecipe {
    pub(crate) fn is_gate(&self, id: &str) -> bool {
        self.goods_doors.iter().any(|gate| gate == id)
    }

    fn stations(&self, depth: f32) -> impl Iterator<Item = f32> {
        let pitch = depth / f32::from(self.frame_count);
        (0..self.frame_count).map(move |i| (f32::from(i) + 0.5) * pitch - depth * 0.5)
    }

    fn validate_frame(&self, r: &BuildingRecipe) -> Result<(), BuildingError> {
        if r.storeys < 2
            || r.church.is_some()
            || r.palladian.is_some()
            || r.walls.style != WallStyle::Plain
            || r.chimney.is_some()
            || !r.partitions.is_empty()
        {
            return Err(BuildingError::new(
                "warehouse",
                "Use an open, multi-storey rectangular store with plain walls and no chimney or partitions.",
            ));
        }
        if !(2..=24).contains(&self.frame_count)
            || !self.frame_count.is_multiple_of(2)
            || !(0.2..=0.6).contains(&self.post_width)
            || !(0.2..=0.65).contains(&self.beam_depth)
            || geometry::ceiling_height(r) - self.beam_depth < 2.1
        {
            return Err(BuildingError::new(
                "warehouse",
                "Use an even number of frames (2–24), 0.2–0.6 m posts and 0.2–0.65 m beams with 2.1 m headroom.",
            ));
        }
        let s = &r.staircase;
        if s.enclosed || s.position.is_some() || s.wall.is_some() || s.axis == StairAxis::Y {
            return Err(BuildingError::new(
                "staircase",
                "Warehouse flights run across the central lifting bay. Use open stairs on the X axis with automatic placement.",
            ));
        }
        Ok(())
    }

    fn wells(&self, r: &BuildingRecipe, run: f32) -> Result<Vec<BoxCollider>, BuildingError> {
        let half = run * 0.5;
        let mut wells = Vec::new();
        let top = r.floor_height(r.storeys - 1) + geometry::ceiling_height(r);
        let pitch = r.depth / f32::from(self.frame_count);
        let radius = (pitch - self.post_width) * 0.5;
        for (index, id) in self.goods_doors.iter().enumerate() {
            let gate = r
                .openings
                .iter()
                .find(|o| o.id == *id)
                .filter(|o| {
                    o.kind == OpeningKind::Door
                        && o.storey == 0
                        && matches!(o.facade, Facade::East | Facade::West)
                        && o.width >= 1.9
                })
                .ok_or_else(|| {
                    BuildingError::new(
                        id,
                        "Choose a ground-floor east or west goods door at least 1.9 m wide.",
                    )
                })?;
            if self.goods_doors[..index].contains(id) {
                return Err(BuildingError::new(
                    id,
                    "A goods door can only be listed once.",
                ));
            }
            let y = gate.facade.point(r, gate.offset, 0., 0.)[1];
            let centre = (y / pitch).round() * pitch;
            let side = if centre == 0. { r.staircase.width } else { 0. };
            if centre.abs() + pitch > r.depth * 0.5 + 0.001
                || (y - centre).abs() + gate.width * 0.5 + side > radius + 0.0001
            {
                return Err(BuildingError::new(
                    id,
                    "Align the gate with a clear bay between frames, leaving space beside the central stairs.",
                ));
            }
            let well = BoxCollider {
                min: [-half, centre - radius, 0.],
                max: [half, centre + radius, top],
            };
            if !wells.contains(&well) {
                wells.push(well);
            }
        }
        Ok(wells)
    }

    // Validated floor heights and riser settings bound this to 85 steps.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub(crate) fn stairs(&self, r: &BuildingRecipe) -> Result<StaircaseLayout, BuildingError> {
        self.validate_frame(r)?;
        let s = r.staircase;
        let pitch = r.floor_height(1);
        let steps = (pitch / s.target_riser).ceil() as u16;
        let run = f32::from(steps) * s.going;
        let aisle = (r.width - run) * 0.5 - r.wall_thickness;
        if aisle < s.landing_depth + self.post_width
            || r.depth / f32::from(self.frame_count)
                < self.post_width + 2. * (r.wall_thickness + 0.6)
        {
            return Err(BuildingError::new(
                "warehouse",
                "Allow room for the posts, a full landing at both ends of the stair and access past the end frames.",
            ));
        }
        let cargo_wells = self.wells(r, run)?;
        let opening = *cargo_wells
            .iter()
            .find(|w| w.min[1] < 0. && w.max[1] > 0.)
            .ok_or_else(|| {
                BuildingError::new(
                    "warehouse.goods_doors",
                    "Place a goods door in the central bay for the stair.",
                )
            })?;
        let mut bounds = opening;
        bounds.min[0] -= s.landing_depth;
        bounds.max[0] += s.landing_depth;
        bounds.max[2] = r.floor_height(r.storeys - 1);
        // The uncut floor serves as the landing at alternating ends of the well.
        let floor_heights: Vec<_> = (0..r.storeys).map(|i| r.floor_height(i)).collect();
        let landings = floor_heights
            .iter()
            .enumerate()
            .map(|(i, &z)| {
                let x = if i % 2 == 0 {
                    bounds.min[0]
                } else {
                    opening.max[0]
                };
                BoxCollider {
                    min: [x, opening.min[1], z - r.floor_thickness],
                    max: [x + s.landing_depth, opening.max[1], z],
                }
            })
            .collect();
        Ok(StaircaseLayout {
            grand: false,
            reversed: false,
            stairwell: None,
            axis: StairAxis::X,
            position: [0., 0.],
            width: s.width,
            going: s.going,
            riser: pitch / f32::from(steps),
            risers_per_flight: steps,
            landing_depth: s.landing_depth,
            floor_heights,
            landings,
            turn_landings: Vec::new(),
            opening,
            bounds,
            cargo_wells,
        })
    }

    // Longitudinal trimmers support the two free edges of each lifting bay.
    fn trimmers(
        &self,
        r: &BuildingRecipe,
        stairs: &StaircaseLayout,
        builder: &mut Builder,
        colliders: &mut Vec<BoxCollider>,
    ) {
        let width = self.post_width * 0.75;
        for &floor in stairs.floor_heights.iter().skip(1) {
            let top = floor - r.floor_thickness;
            for well in &stairs.cargo_wells {
                for x in [well.min[0] - width, well.max[0]] {
                    let trimmer = BoxCollider {
                        min: [x, well.min[1], top - self.beam_depth * 0.75],
                        max: [x + width, well.max[1], top],
                    };
                    joists::timber_box(builder, trimmer, 1);
                    colliders.push(trimmer);
                }
            }
        }
    }

    pub(crate) fn frame(
        &self,
        r: &BuildingRecipe,
        stairs: &StaircaseLayout,
        builder: &mut Builder,
        colliders: &mut Vec<BoxCollider>,
    ) {
        self.trimmers(r, stairs, builder, colliders);
        let inner = r.width * 0.5 - r.wall_thickness;
        let half = self.post_width * 0.5;
        let row = stairs.run() * 0.5 + half;
        for y in self.stations(r.depth) {
            for x in [-row, row] {
                let post = BoxCollider {
                    min: [x - half, y - half, 0.],
                    max: [x + half, y + half, stairs.opening.max[2]],
                };
                builder.cube(MaterialSlot::Timber, post.min, post.max);
                colliders.push(post);
            }
            for level in 0..r.storeys {
                let top = if level + 1 == r.storeys {
                    stairs.opening.max[2]
                } else {
                    r.floor_height(level + 1) - r.floor_thickness
                };
                let beam = BoxCollider {
                    min: [-inner, y - half * 0.85, top - self.beam_depth],
                    max: [inner, y + half * 0.85, top],
                };
                // Seat the beam against the uprights. The continuous collider has
                // the same extent, without doubled timber faces at the ceiling.
                for [left, right] in [
                    [-inner, -row - half],
                    [-row + half, row - half],
                    [row + half, inner],
                ] {
                    let mut span = beam;
                    span.min[0] = left;
                    span.max[0] = right;
                    joists::timber_box(builder, span, 0);
                }
                colliders.push(beam);
            }
        }
    }
}
