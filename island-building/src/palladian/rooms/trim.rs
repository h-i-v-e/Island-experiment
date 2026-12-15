//! Sweep the two mouldings along the exposed room faces, including the stair hall.
use super::{DOOR_WIDTH, HEADER_HEIGHT, HEADER_WIDTH, JAMB_WIDTH, RoomPlan, door_height};
use crate::{
    BuildingRecipe, Facade, MaterialSlot, PartitionAxis,
    collision::BoxCollider,
    geometry::{self, Builder, chimney::SharedChimney},
    openings::clear_spans,
};

// [projection into the room, height relative to the floor or ceiling], in metres.
// Only the foot stops at the stone. The field above it and the rolled cap
// continue at the same height around the breast to the marble jambs.
const HEARTH_LINE: [f32; 2] = [0.026, SharedChimney::HEARTH_HEIGHT];
const SKIRTING_HEIGHT: f32 = 0.193;
const SKIRTING_FOOT: &[[f32; 2]] = &[[0.032, 0.], [0.032, 0.035], [0.026, 0.041], HEARTH_LINE];
const SKIRTING_CAP: &[[f32; 2]] = &[
    HEARTH_LINE,
    [0.026, 0.147],
    [0.032, 0.153],
    [0.032, 0.162],
    [0.026, 0.167],
    [0.020, 0.170],
    [0.016, 0.176],
    [0.015, 0.188],
    [0.011, SKIRTING_HEIGHT],
    [0., SKIRTING_HEIGHT],
];

// A quarter-round hollow between two narrow plaster fillets.
const SCOTIA: &[[f32; 2]] = &[
    [0., -0.180],
    [0.018, -0.180],
    [0.018, -0.163],
    [0.030, -0.159],
    [0.030, -0.150],
    [0.032, -0.127],
    [0.039, -0.104],
    [0.050, -0.083],
    [0.065, -0.065],
    [0.083, -0.050],
    [0.104, -0.039],
    [0.127, -0.032],
    [0.150, -0.030],
    [0.159, -0.030],
    [0.163, -0.018],
    [0.180, -0.018],
    [0.180, 0.],
];

const EPSILON: f32 = 0.000_01;

pub(in crate::palladian) fn append(
    builder: &mut Builder,
    recipe: &BuildingRecipe,
    rooms: &RoomPlan,
) {
    for storey in 0..recipe.storeys {
        let floor = recipe.floor_height(storey);
        let height = if storey + 1 == recipe.storeys {
            geometry::ceiling_height(recipe)
        } else {
            recipe.wall_height
        };
        for (slot, profile, base) in [
            (MaterialSlot::Trim, SKIRTING_FOOT, 0.),
            (MaterialSlot::Trim, SKIRTING_CAP, 0.),
            (MaterialSlot::Ceiling, SCOTIA, height),
        ] {
            // Keep both pieces cut to the same door frames and low sills.
            let bottom = base + profile[0][1];
            let top = if slot == MaterialSlot::Trim {
                SKIRTING_HEIGHT
            } else {
                height
            };
            let mut outline = Outline::shell(recipe, storey, bottom, top);
            outline.add_rooms(recipe, rooms, bottom, top);
            let mut runs = outline.exposed();
            let depth = profile.iter().map(|p| p[0]).fold(0., f32::max);
            fit_returns(&mut runs, depth);
            for run in &runs {
                run.sweep(builder, &runs, slot, profile, floor + base);
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Run {
    along: usize,
    line: f32,
    // Signed fraction of the profile's projection, pointing into the room.
    projection: f32,
    span: [f32; 2],
}

#[derive(Default)]
struct Outline {
    faces: Vec<Run>,
    blocks: Vec<BoxCollider>,
}

impl Outline {
    fn shell(recipe: &BuildingRecipe, storey: u8, bottom: f32, top: f32) -> Self {
        let mut outline = Self::default();
        for facade in Facade::ALL {
            let along = usize::from(matches!(facade, Facade::East | Facade::West));
            let half = facade.length(recipe) * 0.5 - recipe.wall_thickness;
            outline.faces.push(Run {
                along,
                line: facade.point(recipe, 0., 0., recipe.wall_thickness)[1 - along],
                projection: -facade.normal()[1 - along],
                span: [-half, half],
            });
        }
        for opening in recipe.openings.iter().filter(|o| o.storey == storey) {
            let bounds = geometry::frame_bounds(recipe, opening);
            if bounds.min[2] < top && bounds.max[2] > bottom {
                outline.blocks.push(bounds);
            }
        }
        for p in recipe.partitions.iter().filter(|p| p.storey == storey) {
            let along = usize::from(p.axis == PartitionAxis::Y);
            let mut bounds = geometry::partition_bounds(recipe, p);
            outline.faces.extend(Run::pair(bounds, along));
            outline.blocks.push(bounds);
            if bottom < p.door_height {
                bounds.min[along] = p.door_offset - p.door_width * 0.5;
                bounds.max[along] = p.door_offset + p.door_width * 0.5;
                bounds.min[1 - along] -= 0.01;
                bounds.max[1 - along] += 0.01;
                outline.blocks.push(bounds);
            }
        }
        outline
    }

    fn add_rooms(&mut self, recipe: &BuildingRecipe, rooms: &RoomPlan, bottom: f32, top: f32) {
        for wall in &rooms.walls {
            let bounds = wall.bounds(wall.span, [bottom, top], 0.);
            self.faces.extend(Run::pair(bounds, wall.along));
            self.blocks.push(bounds);
            if let Some((_, _, centre)) = wall.entry
                && bottom < door_height(recipe.wall_height) + HEADER_HEIGHT
            {
                let half = DOOR_WIDTH * 0.5
                    + if bottom >= SKIRTING_HEIGHT {
                        HEADER_WIDTH
                    } else {
                        JAMB_WIDTH
                    };
                self.blocks.push(wall.bounds(
                    [centre - half, centre + half],
                    [bottom, top],
                    super::CASING,
                ));
            }
        }
        for chimney in &rooms.chimneys {
            let [hearth, breast, surround] = chimney.trim_bounds(recipe);
            if bottom < hearth.max[2] {
                self.blocks.push(hearth);
            } else {
                self.blocks.push(breast);
                if bottom < surround.max[2] {
                    self.blocks.push(surround);
                }
                for along in 0..2 {
                    self.faces.extend(Run::pair(breast, along));
                }
            }
        }
    }

    fn exposed(self) -> Vec<Run> {
        let Self { faces, blocks } = self;
        let mut runs: Vec<_> = faces
            .into_iter()
            .flat_map(|face| face.exposed(&blocks))
            .collect();
        // The room plan splits the gallery at each bay. A continuous piece of
        // plaster gets one moulding, even when a return limits its projection.
        runs.sort_unstable_by(|a, b| {
            a.along
                .cmp(&b.along)
                .then(a.line.total_cmp(&b.line))
                .then(a.span[0].total_cmp(&b.span[0]))
        });
        runs.dedup_by(|next, prev| {
            if prev.along == next.along
                && (prev.line - next.line).abs() < EPSILON
                && (prev.span[1] - next.span[0]).abs() < EPSILON
                && prev.projection.is_sign_positive() == next.projection.is_sign_positive()
            {
                prev.span[1] = next.span[1];
                return true;
            }
            false
        });
        runs
    }
}

// In a narrow recess the two facing mouldings must share the available
// width. Keep the drop unchanged and only narrow the affected returns.
fn fit_returns(runs: &mut [Run], depth: f32) {
    for i in 0..runs.len() {
        let run = runs[i];
        let length = run.span[1] - run.span[0];
        if length >= 2. * depth {
            continue;
        }
        let inward = [0, 1].map(|end| {
            run.neighbour(end, runs)
                .filter(|&j| (runs[j].projection > 0.) == (end == 0))
        });
        let share = if inward.iter().all(Option::is_some) {
            0.49
        } else {
            0.98
        };
        for j in inward.into_iter().flatten() {
            let projection = &mut runs[j].projection;
            *projection = projection
                .abs()
                .min(length * share / depth)
                .copysign(*projection);
        }
    }
}

impl Run {
    fn pair(bounds: BoxCollider, along: usize) -> [Self; 2] {
        [(bounds.min, -1.), (bounds.max, 1.)].map(|(point, projection)| Self {
            along,
            line: point[1 - along],
            projection,
            span: [bounds.min[along], bounds.max[along]],
        })
    }

    // Test just beyond the face so its own wall never hides it. This also
    // cuts the back of a single breast where it meets the gallery partition.
    fn exposed(self, blocks: &[BoxCollider]) -> impl Iterator<Item = Self> {
        let across = 1 - self.along;
        let plane = self.line + self.projection * EPSILON;
        let cuts = blocks
            .iter()
            .filter(|b| b.min[across] < plane && b.max[across] > plane)
            .map(|b| [b.min[self.along], b.max[self.along]])
            .collect();
        clear_spans(self.span, cuts)
            .into_iter()
            .filter(|[a, b]| b - a > EPSILON)
            .map(move |span| Self { span, ..self })
    }

    fn neighbour(self, end: usize, runs: &[Self]) -> Option<usize> {
        let at = self.span[end];
        runs.iter().position(|other| {
            other.along != self.along
                && (other.line - at).abs() < EPSILON
                && other.span.iter().any(|p| (p - self.line).abs() < EPSILON)
        })
    }

    fn sweep(
        self,
        builder: &mut Builder,
        runs: &[Self],
        slot: MaterialSlot,
        profile: &[[f32; 2]],
        base: f32,
    ) {
        // Both pieces use the same pair of projections to form their mitre,
        // including the reverse corners on a projecting chimney breast.
        let joints = [0, 1].map(|end| self.neighbour(end, runs).map(|i| runs[i].projection));
        let point = |end: usize, [depth, height]: [f32; 2]| {
            let mut p = [0., 0., base + height];
            p[self.along] = self.span[end] + depth * joints[end].unwrap_or(0.);
            p[1 - self.along] = self.line + depth * self.projection;
            p
        };
        let reverse = (self.along == 0) == (self.projection > 0.);
        for &[a, b] in profile.array_windows() {
            let mut face = [point(0, a), point(1, a), point(1, b), point(0, b)];
            if reverse {
                face.reverse();
            }
            builder.face(slot, face);
            // Close exposed cuts at stone hearths, door jambs and low sills.
            for (end, joint) in joints.iter().enumerate() {
                if joint.is_some() || b[1] - a[1] < EPSILON {
                    continue;
                }
                let mut cap = [
                    point(end, [0., a[1]]),
                    point(end, a),
                    point(end, b),
                    point(end, [0., b[1]]),
                ];
                if reverse == (end == 0) {
                    cap.reverse();
                }
                builder.face(slot, cap);
            }
        }
    }
}
