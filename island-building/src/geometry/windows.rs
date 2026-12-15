//! Near-LOD window casing, recessed sash and projecting weather sill.
use super::Builder;
use crate::window_panes::PaneGrid;
use crate::{
    BuildingRecipe, MaterialSlot, OpeningKind, OpeningRecipe, PartitionAxis, collision::BoxCollider,
};

pub(super) const CASING_WIDTH: f32 = 0.065;
pub(super) const SILL_DROP: f32 = 0.07;
const SILL_HORN: f32 = 0.07;
const SILL_PROJECTION: f32 = 0.12;
const LINING: f32 = 0.012;
const INSIDE_WIDTH: f32 = 0.10;
const INSIDE_HORN: f32 = 0.015;
const INSIDE_PROJECTION: f32 = 0.055;
pub(super) const GLASS_INSET: f32 = 0.04;

struct Frame<'a> {
    recipe: &'a BuildingRecipe,
    opening: &'a OpeningRecipe,
}

impl Frame<'_> {
    fn point(&self, u: f32, z: f32, inward: f32) -> [f32; 3] {
        self.opening.facade.point(self.recipe, u, z, inward)
    }

    fn bounds(&self, x: [f32; 2], z: [f32; 2], depth: [f32; 2]) -> BoxCollider {
        let a = self.point(x[0], z[0], depth[0]);
        let b = self.point(x[1], z[1], depth[1]);
        BoxCollider {
            min: std::array::from_fn(|i| a[i].min(b[i])),
            max: std::array::from_fn(|i| a[i].max(b[i])),
        }
    }

    fn timber(&self, builder: &mut Builder, x: [f32; 2], z: [f32; 2], depth: [f32; 2]) {
        let bounds = self.bounds(x, z, depth);
        builder.cube(MaterialSlot::Trim, bounds.min, bounds.max);
    }
}

pub(super) fn casing(builder: &mut Builder, recipe: &BuildingRecipe, opening: &OpeningRecipe) {
    let frame = Frame { recipe, opening };
    let a = opening.offset - opening.width * 0.5;
    let c = opening.offset + opening.width * 0.5;
    let bottom = opening.sill;
    let top = bottom + opening.height;
    // The architrave covers the wall joint; its lining extends through the wall.
    for (x, z) in [
        ([a - CASING_WIDTH, a], [bottom, top + CASING_WIDTH]),
        ([c, c + CASING_WIDTH], [bottom, top + CASING_WIDTH]),
        ([a, c], [top, top + CASING_WIDTH]),
    ] {
        frame.timber(builder, x, z, [-0.03, 0.015]);
    }
    for (x, z) in [
        ([a - LINING, a + LINING], [bottom, top]),
        ([c - LINING, c + LINING], [bottom, top]),
        ([a + LINING, c - LINING], [top - LINING, top + LINING]),
    ] {
        frame.timber(builder, x, z, [0., recipe.wall_thickness + LINING]);
    }
    sash(builder, &frame, [a, c], [bottom, top]);
    let sill_top = sill(builder, &frame, [a - SILL_HORN, c + SILL_HORN], bottom);
    if recipe.palladian.is_some() {
        InsideCasing::fit(&frame).append(builder, &frame, [a, c], sill_top);
    }
}

struct InsideCasing {
    width: f32,
    head: f32,
}

impl InsideCasing {
    // Fit the architrave to the available plaster without moving a fixed bay.
    fn fit(frame: &Frame<'_>) -> Self {
        let r = frame.recipe;
        let o = frame.opening;
        let top = o.sill + o.height;
        let mut head = INSIDE_WIDTH.min(super::ceiling_height(r) - top);
        let full = INSIDE_WIDTH + INSIDE_HORN;
        let mut clearance = full;
        for other in r
            .openings
            .iter()
            .filter(|p| p.facade == o.facade && p.storey == o.storey && p.id != o.id)
        {
            let gap = (o.offset - other.offset).abs() - (o.width + other.width) * 0.5;
            if gap >= 2. * full {
                continue;
            }
            // Stacked openings share the space vertically. Otherwise reserve
            // the neighbouring door casing or split the pier between windows.
            if other.sill >= top + CASING_WIDTH + SILL_DROP {
                head = head.min(other.sill - top - SILL_DROP);
            } else if o.sill < other.sill + other.height + CASING_WIDTH + SILL_DROP {
                clearance = clearance.min(match other.kind {
                    OpeningKind::Window => gap * 0.5,
                    OpeningKind::Door => gap - super::DOOR_FRAME_WIDTH,
                });
            }
        }
        let tangent = o.facade.tangent();
        for partition in r.partitions.iter().filter(|p| p.storey == o.storey) {
            let across = usize::from(partition.axis == PartitionAxis::X);
            if tangent[across] != 0. {
                let gap = (o.offset - partition.offset * tangent[across]).abs();
                clearance = clearance.min(gap - (o.width + r.wall_thickness) * 0.5);
            }
        }
        Self {
            width: clearance - INSIDE_HORN,
            head,
        }
    }

    fn append(&self, builder: &mut Builder, frame: &Frame<'_>, [a, c]: [f32; 2], sill_top: f32) {
        let wall = frame.recipe.wall_thickness;
        let sill = frame.opening.sill;
        let horn = self.width + INSIDE_HORN;
        frame.timber(
            builder,
            [a - horn, c + horn],
            [sill - 0.008, sill_top],
            [wall, wall + INSIDE_PROJECTION],
        );
        frame.timber(
            builder,
            [a - self.width, c + self.width],
            [sill - SILL_DROP, sill - 0.008],
            [wall, wall + 0.035],
        );
        self.architrave(builder, frame, [a, c], sill_top);
    }

    fn architrave(
        &self,
        builder: &mut Builder,
        frame: &Frame<'_>,
        [a, c]: [f32; 2],
        sill_top: f32,
    ) {
        let wall = frame.recipe.wall_thickness;
        let top = frame.opening.sill + frame.opening.height;
        // Run a raised inner bead, flat band and stepped outer edge up both
        // jambs and across the head. Each corner shares the same mitre.
        let contour = |[fraction, depth]: [f32; 2]| {
            let side = LINING + (self.width - LINING) * fraction;
            let high = top + LINING + (self.head - LINING) * fraction;
            [
                [a - side, sill_top],
                [a - side, high],
                [c + side, high],
                [c + side, sill_top],
            ]
            .map(|[x, z]| frame.point(x, z, wall + depth))
        };
        let profile = [
            [0., LINING],
            [0., 0.023],
            [0.07, 0.029],
            [0.14, 0.029],
            [0.20, 0.023],
            [0.72, 0.023],
            [0.82, 0.034],
            [1., 0.034],
            [1., 0.],
        ];
        for &[inner, outer] in profile.array_windows() {
            let [inside, outside] = [inner, outer].map(contour);
            for i in 0..3 {
                builder.face(
                    MaterialSlot::Trim,
                    [inside[i], outside[i], outside[i + 1], inside[i + 1]],
                );
            }
        }
    }
}

fn sash(builder: &mut Builder, frame: &Frame<'_>, x: [f32; 2], z: [f32; 2]) {
    let [a, c] = x;
    let [bottom, top] = z;
    // Match the existing glass/collision plane; the bars now sit around the glass.
    let glass = frame.recipe.wall_thickness * 0.48;
    let half_depth = (frame.recipe.wall_thickness * 0.175).min(0.024);
    let depth = [glass - half_depth, glass + half_depth];
    let grid = PaneGrid::new(frame.recipe, frame.opening);
    for (x, z) in sash_bars(&grid, [a, c], [bottom, top]) {
        frame.timber(builder, x, z, depth);
    }
}

fn sash_bars(
    grid: &PaneGrid,
    [a, c]: [f32; 2],
    [bottom, top]: [f32; 2],
) -> impl Iterator<Item = ([f32; 2], [f32; 2])> + '_ {
    [
        ([a + LINING, grid.left], [bottom + LINING, top - LINING]),
        ([grid.right, c - LINING], [bottom + LINING, top - LINING]),
        ([grid.left, grid.right], [grid.top, top - LINING]),
        ([grid.left, grid.right], [bottom + LINING, grid.bottom]),
    ]
    .into_iter()
    .chain(grid.bars())
}

/// The opaque middle LOD retains the pane pattern using front-facing ribbons.
pub(crate) fn proxy(builder: &mut Builder, recipe: &BuildingRecipe, opening: &OpeningRecipe) {
    let frame = Frame { recipe, opening };
    let grid = PaneGrid::new(recipe, opening);
    let x = [
        opening.offset - opening.width * 0.5,
        opening.offset + opening.width * 0.5,
    ];
    let z = [opening.sill, opening.sill + opening.height];
    for ([left, right], [bottom, top]) in sash_bars(&grid, x, z) {
        builder.face(
            MaterialSlot::Trim,
            [
                frame.point(left, bottom, -0.045),
                frame.point(right, bottom, -0.045),
                frame.point(right, top, -0.045),
                frame.point(left, top, -0.045),
            ],
        );
    }
}

fn sill(builder: &mut Builder, frame: &Frame<'_>, x: [f32; 2], height: f32) -> f32 {
    let [a, c] = x;
    let front = -SILL_PROJECTION;
    let end = frame.recipe.wall_thickness + 0.025;
    let bottom = height - SILL_DROP;
    // One raised surface closes the wall joint and replaces the bottom lining.
    // Keep the shallow fall, with the low edge above the opening's lower cut.
    let low = height + 0.01;
    // Stop at the plaster where the flat interior sill takes over, preserving
    // the weather sill's original fall through the opening.
    let (back, high) = if frame.recipe.palladian.is_some() {
        (
            frame.recipe.wall_thickness,
            height + 0.037 - 0.027 * 0.025 / (end - front),
        )
    } else {
        (end, height + 0.037)
    };
    for face in [
        [
            [a, front, bottom],
            [c, front, bottom],
            [c, front, low],
            [a, front, low],
        ],
        [
            [c, back, bottom],
            [a, back, bottom],
            [a, back, high],
            [c, back, high],
        ],
        [
            [a, back, bottom],
            [a, front, bottom],
            [a, front, low],
            [a, back, high],
        ],
        [
            [c, front, bottom],
            [c, back, bottom],
            [c, back, high],
            [c, front, low],
        ],
        [
            [a, front, low],
            [c, front, low],
            [c, back, high],
            [a, back, high],
        ],
        [
            [a, back, bottom],
            [c, back, bottom],
            [c, front, bottom],
            [a, front, bottom],
        ],
    ] {
        builder.face(
            MaterialSlot::Trim,
            face.map(|[u, v, z]| frame.point(u, z, v)),
        );
    }
    high
}

/// Skirting and scotia butt against the casing, underneath the sill overhang.
pub(super) fn inside_bounds(recipe: &BuildingRecipe, opening: &OpeningRecipe) -> BoxCollider {
    let frame = Frame { recipe, opening };
    let inside = InsideCasing::fit(&frame);
    let half = opening.width * 0.5 + inside.width;
    frame.bounds(
        [opening.offset - half, opening.offset + half],
        [
            opening.sill - SILL_DROP,
            opening.sill + opening.height + inside.head,
        ],
        [
            recipe.wall_thickness,
            recipe.wall_thickness + INSIDE_PROJECTION,
        ],
    )
}

pub(crate) fn bounds(recipe: &BuildingRecipe, opening: &OpeningRecipe) -> BoxCollider {
    let frame = Frame { recipe, opening };
    let (horn, head, projection) = if recipe.palladian.is_some() {
        let inside = InsideCasing::fit(&frame);
        (
            (inside.width + INSIDE_HORN).max(SILL_HORN),
            inside.head.max(CASING_WIDTH),
            INSIDE_PROJECTION,
        )
    } else {
        (SILL_HORN, CASING_WIDTH, 0.025)
    };
    frame.bounds(
        [
            opening.offset - opening.width * 0.5 - horn,
            opening.offset + opening.width * 0.5 + horn,
        ],
        [
            opening.sill - SILL_DROP,
            opening.sill + opening.height + head,
        ],
        [-SILL_PROJECTION, recipe.wall_thickness + projection],
    )
}
