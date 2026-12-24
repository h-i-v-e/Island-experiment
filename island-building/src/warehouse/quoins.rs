//! Alternating dressed stone returns at the exposed corners of a brick store.
use crate::{BuildingLod, BuildingRecipe, Facade, MaterialSlot, RoofKind, geometry::Builder};

// Two brick lengths on the long face, one on the return.
const COURSE: f32 = 0.25;
const LONG: f32 = 0.45;
const PROJECTION: f32 = 0.03;
const CHAMFER: f32 = 0.008;

pub(crate) struct Quoins {
    ends: [[Option<Stack>; 2]; 4],
}

struct Stack {
    sign: f32,
    half: f32,
    clearance: f32,
    height: f32,
    courses: u16,
}

impl Quoins {
    /// An attached room has two free corners. Its back wall is buried in the main building.
    pub(crate) fn new(r: &BuildingRecipe, back: Option<Facade>) -> Self {
        let ends = Facade::ALL.map(|facade| {
            [(-1., 3), (1., 1)].map(|(sign, step)| {
                let adjacent = Facade::ALL[(facade.index() + step) % 4];
                if back == Some(facade) || back == Some(adjacent) {
                    return None;
                }
                Stack::new(r, facade, sign)
            })
        });
        Self { ends }
    }

    pub(crate) fn append(&self, r: &BuildingRecipe, lod: &mut BuildingLod, detailed: bool) {
        let mut builder = Builder::from_lod(std::mem::take(lod));
        for facade in Facade::ALL {
            for stack in self.ends[facade.index()].iter().flatten() {
                for course in 0..stack.courses {
                    stack.block(&mut builder, r, facade, course, detailed);
                }
            }
        }
        *lod = builder.finish();
    }

    /// The far atlas uses the same course boundaries and alternating lengths as the mesh.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub(crate) fn relief(&self, chart: usize, [along, z]: [f32; 2]) -> Option<f32> {
        let stack = self.ends[chart][usize::from(along > 0.)].as_ref()?;
        if z < 0. || z > stack.height {
            return None;
        }
        let course = ((z / COURSE) as u16).min(stack.courses - 1);
        let edge = stack.reach(course) - (stack.half - along.abs());
        if edge < 0. {
            return None;
        }
        let joint = (z - stack.level(course)).min(stack.level(course + 1) - z);
        Some(PROJECTION * (edge.min(joint) / CHAMFER).min(1.))
    }
}

impl Stack {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn new(r: &BuildingRecipe, facade: Facade, sign: f32) -> Option<Self> {
        let half = facade.length(r) * 0.5;
        let clearance = r
            .openings
            .iter()
            .filter(|o| o.facade == facade)
            .map(|o| half - sign * o.offset - o.width * 0.5 - 0.09)
            .fold(LONG.min(half), f32::min);
        let corner = facade.point(r, sign * half, 0., 0.);
        let high = r.roof.kind == RoofKind::Shed && corner[0] > 0.;
        let height = r.eaves_height() + if high { r.roof.rise } else { 0. };
        // Absorb any small remainder in the last stone, avoiding a sliver at the eaves.
        let courses = (height / COURSE).round().max(1.) as u16;
        (clearance > CHAMFER).then_some(Self {
            sign,
            half,
            clearance,
            height,
            courses,
        })
    }

    fn level(&self, course: u16) -> f32 {
        if course == self.courses {
            self.height
        } else {
            f32::from(course) * COURSE
        }
    }

    fn reach(&self, course: u16) -> f32 {
        let long = course.is_multiple_of(2) == (self.sign > 0.);
        self.clearance.min(if long { LONG } else { LONG * 0.5 })
    }

    fn block(
        &self,
        b: &mut Builder,
        r: &BuildingRecipe,
        facade: Facade,
        course: u16,
        detailed: bool,
    ) {
        let bottom = self.level(course);
        let top = self.level(course + 1);
        let reach = self.reach(course);
        // The outside edge projects equally past both wall planes, meeting its other
        // half exactly on the mitre. Only the three edges against brick need returns.
        let outline = |depth: f32, inset: f32| {
            let outer = self.sign * (self.half + depth);
            let inner = self.sign * (self.half - reach + inset);
            [
                [outer, bottom + inset],
                [inner, bottom + inset],
                [inner, top - inset],
                [outer, top - inset],
            ]
            .map(|[x, z]| facade.point(r, x, z, -depth))
        };
        let mut face = |mut points: [[f32; 3]; 4]| {
            if self.sign > 0. {
                points.reverse();
            }
            b.quad(
                MaterialSlot::StoneSlab,
                points,
                points.map(|[x, y, z]| [(x + y) * 0.5, z * 0.5]),
            );
        };
        let mut last = outline(0., 0.);
        for (depth, inset) in [(PROJECTION - CHAMFER, CHAMFER / 3.), (PROJECTION, CHAMFER)] {
            if !detailed && depth < PROJECTION {
                continue;
            }
            let next = outline(depth, inset);
            for i in 0..3 {
                face([last[i], last[i + 1], next[i + 1], next[i]]);
            }
            last = next;
        }
        face(last);
    }
}
