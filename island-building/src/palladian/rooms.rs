//! Occupied rooms on three sides of the stair gallery. Coordinates are in building space.
mod hall;
pub(super) mod trim;
pub(crate) use hall::Hall;

use crate::{
    BuildingError, BuildingRecipe, DoorDescriptor, DoorStyle, Facade, MaterialSlot, PartitionAxis,
    collision::BoxCollider,
    geometry::{self, Builder, chimney::SharedChimney, interior_wall, slabs},
    storeys::Structure,
};

const WALKWAY: f32 = 2.0;
pub(crate) const HALF_WALL: f32 = 0.10;
const CASING: f32 = 0.055;
const ROOM_DEPTH: f32 = 1.65;
const DOOR_WIDTH: f32 = 1.18;
const JAMB_WIDTH: f32 = 0.09;
const HEADER_WIDTH: f32 = 0.13;
const HEADER_HEIGHT: f32 = 0.12;

fn door_height(wall_height: f32) -> f32 {
    (wall_height - 0.18).min(2.55)
}

struct Wall {
    along: usize,
    line: f32,
    span: [f32; 2],
    entry: Option<(Facade, usize, f32)>,
}

impl Wall {
    fn solid(along: usize, line: f32, span: [f32; 2]) -> Self {
        Self {
            along,
            line,
            span,
            entry: None,
        }
    }

    fn bounds(&self, span: [f32; 2], z: [f32; 2], projection: f32) -> BoxCollider {
        let [mut min, mut max] = [[0., 0., z[0]], [0., 0., z[1]]];
        min[self.along] = span[0];
        max[self.along] = span[1];
        min[1 - self.along] = self.line - HALF_WALL - projection;
        max[1 - self.along] = self.line + HALF_WALL + projection;
        BoxCollider { min, max }
    }

    fn append(
        &self,
        builder: &mut Builder,
        walls: &mut Vec<BoxCollider>,
        doors: &mut Vec<DoorDescriptor>,
        z: [f32; 2],
        storey: u8,
    ) {
        let bounds = self.bounds(self.span, z, 0.);
        let Some((facade, bay, centre)) = self.entry else {
            walls.push(bounds);
            return;
        };
        let height = door_height(z[1] - z[0]);
        let doorway = interior_wall::Doorway {
            centre,
            width: DOOR_WIDTH,
            height,
        };
        walls.extend(interior_wall::solids(bounds, Some(doorway)));
        let left = centre - DOOR_WIDTH * 0.5;
        let right = centre + DOOR_WIDTH * 0.5;
        let top = z[0] + height;
        let foot = z[0] + geometry::DOOR_FRAME_FLOOR_CLEARANCE;
        for (range, heights, projection) in [
            ([left - JAMB_WIDTH, left], [foot, top], 0.035),
            ([right, right + JAMB_WIDTH], [foot, top], 0.035),
            (
                [left - JAMB_WIDTH, right + JAMB_WIDTH],
                [top, top + 0.08],
                0.035,
            ),
            (
                [left - HEADER_WIDTH, right + HEADER_WIDTH],
                [top + 0.08, top + HEADER_HEIGHT],
                CASING,
            ),
        ] {
            let trim = self.bounds(range, heights, projection);
            builder.cube(MaterialSlot::Trim, trim.min, trim.max);
        }

        let tangent = facade.tangent();
        let across = 1 - self.along;
        let mut hinge = [0., 0., z[0] + geometry::DOOR_FLOOR_CLEARANCE];
        hinge[self.along] =
            centre - tangent[self.along] * (DOOR_WIDTH * 0.5 - geometry::DOOR_EDGE_CLEARANCE);
        hinge[across] = self.line + facade.normal()[across] * HALF_WALL;
        doors.push(geometry::door_leaf_at(
            format!("palladian-room-{storey}-{}-{bay}", facade.name()),
            [DOOR_WIDTH, height],
            hinge,
            [tangent[1].atan2(tangent[0]), -std::f32::consts::FRAC_PI_2],
            DoorStyle::FrameAndPanel,
            false,
            0.5,
        ));
    }
}

/// A vertical stack needs one divider line clear of the casings on every floor.
fn pier(recipe: &BuildingRecipe, facade: Facade, target: f32, range: [f32; 2]) -> Option<f32> {
    let along = usize::from(matches!(facade, Facade::East | Facade::West));
    let openings: Vec<_> = recipe
        .openings
        .iter()
        .filter(|o| o.facade == facade)
        .map(|o| {
            let centre = facade.tangent()[along] * o.offset;
            let margin = o.width * 0.5 + HALF_WALL + 0.12;
            [centre - margin, centre + margin]
        })
        .collect();
    nearest_clear(target, range, &openings)
}

fn nearest_clear(target: f32, [min, max]: [f32; 2], openings: &[[f32; 2]]) -> Option<f32> {
    if min > max {
        return None;
    }
    [target.clamp(min, max), min, max]
        .into_iter()
        .chain(openings.iter().flatten().copied())
        .filter(|p| (min..=max).contains(p) && openings.iter().all(|[a, b]| p <= a || p >= b))
        .min_by(|a, b| (a - target).abs().total_cmp(&(b - target).abs()))
}

fn frontage(walls: &mut Vec<Wall>, facade: Facade, line: f32, range: [f32; 2], split: Option<f32>) {
    // Keep the swinging leaf and its casing clear of the projecting hearth
    // even when a fixed window pushes the divider close to one end of the wing.
    let clearance = SharedChimney::PAIRED_HEARTH_EXTENT + DOOR_WIDTH * 0.5 + 0.10;
    let mut start = range[0];
    for (bay, end) in split.into_iter().chain([range[1]]).enumerate() {
        let middle = start.midpoint(end);
        let centre = match split {
            Some(line) if bay == 0 => middle.min(line - clearance),
            Some(line) => middle.max(line + clearance),
            None => middle,
        };
        walls.push(Wall {
            along: usize::from(facade != Facade::North),
            line,
            span: [start, end],
            entry: Some((facade, bay + 1, centre)),
        });
        start = end;
    }
}

#[derive(Default)]
pub(crate) struct RoomPlan {
    walls: Vec<Wall>,
    pub(crate) chimneys: Vec<SharedChimney>,
    pub(crate) shafts: Vec<BoxCollider>,
}

impl RoomPlan {
    pub(crate) fn new(recipe: &BuildingRecipe, hall: Hall) -> Self {
        let outer_x = recipe.width * 0.5 - recipe.wall_thickness;
        let north = recipe.depth * 0.5 - recipe.wall_thickness;
        let Hall {
            side: east,
            rear,
            gallery_start,
        } = hall;
        let west = -east;
        let mut plan = Self::default();
        for (facade, side, span) in [
            (Facade::West, west, [-outer_x, west - HALF_WALL]),
            (Facade::East, east, [east + HALF_WALL, outer_x]),
        ] {
            plan.walls
                .push(Wall::solid(1, side, [-north, gallery_start]));
            plan.wing(recipe, facade, side, [gallery_start, rear], span);
            plan.walls.push(Wall::solid(1, side, [rear, north]));
        }
        plan.wing(
            recipe,
            Facade::North,
            rear,
            [west + HALF_WALL, east - HALF_WALL],
            [rear + HALF_WALL, north],
        );
        plan.shafts = plan
            .chimneys
            .iter()
            .map(|c| c.stack_bounds(recipe))
            .collect();
        plan
    }

    fn wing(
        &mut self,
        recipe: &BuildingRecipe,
        facade: Facade,
        wall: f32,
        range: [f32; 2],
        span: [f32; 2],
    ) {
        let split = pier(
            recipe,
            facade,
            range[0].midpoint(range[1]),
            [range[0] + 2.8, range[1] - 2.8],
        );
        frontage(&mut self.walls, facade, wall, range, split);
        let along = usize::from(facade == Facade::North);
        if let Some(line) = split {
            // Leave the whole breast clear of plaster, including the open firebox.
            let mid = span[0].midpoint(span[1]);
            let width = (span[1] - span[0] - 2. * crate::ChimneyRecipe::MANTEL_OVERHANG).min(1.8);
            self.walls
                .push(Wall::solid(along, line, [span[0], mid - width * 0.5]));
            self.walls
                .push(Wall::solid(along, line, [mid + width * 0.5, span[1]]));
            let mut centre = [line; 2];
            centre[along] = mid;
            self.chimneys.push(SharedChimney {
                centre,
                facing: if along == 0 {
                    Facade::South
                } else {
                    Facade::West
                },
                width,
                double_sided: true,
            });
        } else {
            // No common pier. The one room opens off the middle of the gallery
            // wall, so put a single hearth at its far end, facing away from the hall.
            let end = if facade == Facade::North {
                range[1]
            } else {
                recipe.depth * 0.5 - recipe.wall_thickness
            };
            let mut centre = [end - 1.25; 2];
            centre[along] =
                wall + facade.normal()[along] * (HALF_WALL + SharedChimney::SINGLE_DEPTH * 0.5);
            self.chimneys.push(SharedChimney {
                centre,
                facing: facade,
                width: 1.6,
                double_sided: false,
            });
        }
    }
}

pub(super) fn generate(
    recipe: &BuildingRecipe,
    plan: &RoomPlan,
    structure: &mut Structure,
) -> Result<usize, BuildingError> {
    let mut builder = Builder::from_lod(std::mem::take(&mut structure.near));
    let initial = structure.doors.len();
    for storey in 0..recipe.storeys {
        let base = recipe.floor_height(storey);
        let z = [base, base + recipe.wall_height];
        let start = structure.colliders.len();
        for wall in &plan.walls {
            let bounds = wall.bounds(wall.span, z, 0.);
            for p in recipe.partitions.iter().filter(|p| p.storey == storey) {
                let axis = usize::from(p.axis == PartitionAxis::X);
                if p.offset + recipe.wall_thickness * 0.5 > bounds.min[axis]
                    && p.offset - recipe.wall_thickness * 0.5 < bounds.max[axis]
                {
                    return Err(BuildingError::new(
                        &p.id,
                        "This partition crosses a generated Palladian room wall.",
                    ));
                }
            }
            wall.append(
                &mut builder,
                &mut structure.colliders,
                &mut structure.doors,
                z,
                storey,
            );
        }
        slabs::joined_boxes(
            &mut builder,
            MaterialSlot::Interior,
            &structure.colliders[start..],
        );
        for chimney in &plan.chimneys {
            chimney.fireplace(&mut builder, recipe, storey, &mut structure.colliders);
        }
    }
    for chimney in &plan.chimneys {
        chimney.stack(&mut builder, recipe, Some(&mut structure.colliders));
    }
    for door in &structure.doors[initial..] {
        if recipe.openings.iter().any(|o| o.id == door.id)
            || recipe.partitions.iter().any(|p| p.id == door.id)
        {
            return Err(BuildingError::new(
                &door.id,
                "This ID is already used by a Palladian room door.",
            ));
        }
    }
    structure.near = builder.finish();
    Ok(structure.doors.len() - initial)
}
