//! Give the quay a dry, level landward join and a submerged seaward face.

use super::{Island, MAX_EDGE_METRES, contains, overlaps};
use crate::{
    DecorationClearance, ISLAND_WORLD_METRES, Vec2,
    piers::{
        PierLayout,
        quay::{BACK, FRONT, HALF_WIDTH},
    },
    terrain::roadside_fields::geometry,
};

// The final two metres outside the slab keep triangles crossing its edge
// below the paving. Taper before reaching the breakwater abutments.
const SIDE_BLEND: f32 = 4.;
const LAND_BLEND: f32 = 10.;
const PAVING_DEPTH: f32 = 0.08;
const FRONT_DEPTH: f32 = 0.8;

impl PierLayout {
    /// Include the shoulders and faces incident on a graded vertex when
    /// clearing vegetation. The smaller paved footprint still governs routing.
    pub(crate) fn quay_grading_clearance(&self) -> DecorationClearance {
        self.quay_grade_area(MAX_EDGE_METRES)
    }

    fn quay_grade_area(&self, margin: f32) -> DecorationClearance {
        let back = BACK - LAND_BLEND;
        let front = FRONT + SIDE_BLEND;
        DecorationClearance {
            centre: (self.shore + self.axis * back.midpoint(front)).to_array(),
            half_extents: [
                (front - back) * 0.5 + margin,
                HALF_WIDTH + SIDE_BLEND + margin,
            ],
            yaw: self.axis.to_angle(),
        }
    }
}

fn corners(area: &DecorationClearance) -> [Vec2; 4] {
    let centre = Vec2::from_array(area.centre);
    let axis = Vec2::from_angle(area.yaw);
    let along = axis * area.half_extents[0];
    let side = axis.perp() * area.half_extents[1];
    [
        centre - along - side,
        centre + along - side,
        centre + along + side,
        centre - along + side,
    ]
}

pub(super) struct QuayGrade {
    pub(super) bounds: [Vec2; 2],
    shore: Vec2,
    axis: Vec2,
    landing: f32,
    seabed: f32,
}

impl QuayGrade {
    pub(super) fn new(layout: PierLayout) -> Self {
        Self {
            bounds: geometry::bounds(&corners(&layout.quay_grade_area(0.))),
            shore: layout.shore,
            axis: layout.axis,
            landing: layout.deck_height - PAVING_DEPTH,
            seabed: layout.berth.position.z - FRONT_DEPTH,
        }
    }

    fn local(&self, point: Vec2) -> Vec2 {
        let delta = point - self.shore;
        Vec2::new(delta.dot(self.axis), delta.dot(self.axis.perp()))
    }

    pub(super) fn road_join(&self, point: Vec2) -> bool {
        let local = self.local(point);
        local.x <= BACK + MAX_EDGE_METRES && local.y.abs() <= 5.
    }

    pub(super) fn grade(&self, point: Vec2, bed: f32) -> f32 {
        if !contains(self.bounds, point) {
            return bed;
        }
        let Vec2 { x, y } = self.local(point);
        let edge = (x - FRONT).max(y.abs() - HALF_WIDTH);
        let blend = falloff(edge, MAX_EDGE_METRES, SIDE_BLEND)
            * falloff(BACK - x, MAX_EDGE_METRES, LAND_BLEND);
        if blend <= 0. {
            return bed;
        }

        // Only fill at the landward end. The rest of the platform is borne by
        // the masonry, so never shoal an existing basin or bank up its sides.
        let fill = falloff(x, BACK + MAX_EDGE_METRES, BACK + 8.);
        let dry = falloff(x, FRONT - 6., FRONT - MAX_EDGE_METRES);
        let ceiling = (self.landing - self.seabed).mul_add(dry, self.seabed);
        let target = (self.landing - bed).mul_add(fill, bed).min(ceiling);
        (target - bed).mul_add(blend, bed)
    }
}

fn falloff(distance: f32, start: f32, end: f32) -> f32 {
    let t = ((distance - start) / (end - start)).clamp(0., 1.);
    1. - t * t * (3. - 2. * t)
}

impl Island {
    /// The former ramp survey only checks a narrow path up the beach. Reserve
    /// the full yard, cut slopes and any faces incident on a moved vertex.
    pub(crate) fn quay_site_clear(
        &self,
        layout: PierLayout,
        blockers: &[DecorationClearance],
    ) -> bool {
        let footprint = corners(&layout.quay_grading_clearance());
        let [min, max] = geometry::bounds(&footprint);
        let obstructed = self.town_protected_ground().iter().any(|area| {
            let [a, b] = [area.min, area.max].map(Vec2::from_array);
            overlaps([min, max], a, b)
                && geometry::overlaps(
                    &footprint,
                    &[a, Vec2::new(b.x, a.y), b, Vec2::new(a.x, b.y)],
                )
        });
        if obstructed
            || blockers
                .iter()
                .any(|blocker| geometry::overlaps(&footprint, &corners(blocker)))
        {
            return false;
        }

        let water = self.river_mesh();
        !water.triangles.chunks_exact(3).any(|face| {
            let points = [0, 1, 2]
                .map(|i| water.vertices[face[i] as usize].truncate() * ISLAND_WORLD_METRES);
            let [a, b] = geometry::bounds(&points);
            overlaps([min, max], a, b) && geometry::overlaps(&footprint, &points)
        })
    }
}
