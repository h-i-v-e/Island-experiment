//! One footprint for the survey, terrain, quay paving and dockyard warehouse.
//! X runs seaward from the surveyed shore, Y follows the pier's left normal.

use super::PierLayout;
use crate::{DecorationClearance, Vec2, Vec3};

pub(crate) const FRONT: f32 = 2.;
pub(crate) const BACK: f32 = -20.;
pub(crate) const HALF_WIDTH: f32 = 20.;
/// Inner and outer offsets of the breakwater walk, opposite the berth.
pub(crate) const BRIDGE_ACROSS: [f32; 2] = [6.65, 9.5];

// The east gates of dockyard-warehouse.json open towards the water. Its
// tally office extends the south end of the main block in the -Y direction.
const APRON: f32 = 5.;
const STORE_WIDTH: f32 = 10.8;
const STORE_LENGTH: f32 = 27.;
const OFFICE_DEPTH: f32 = 3.75;
const EAVES_ALLOWANCE: f32 = 0.5;
pub(crate) const WAREHOUSE_X: f32 = FRONT - APRON - STORE_WIDTH * 0.5;

impl PierLayout {
    /// Centre of the main block at the height of the working yard.
    #[must_use]
    pub fn warehouse_position(&self) -> Vec3 {
        (self.shore + self.axis * WAREHOUSE_X).extend(self.deck_height)
    }

    /// The street meets the landward edge opposite the central yard gate.
    #[must_use]
    pub fn quay_road(&self) -> Vec3 {
        (self.shore + self.axis * BACK).extend(self.deck_height)
    }

    #[must_use]
    pub fn quay_clearance(&self) -> DecorationClearance {
        let centre = self.shore + self.axis * f32::midpoint(BACK, FRONT);
        self.footprint(centre, (FRONT - BACK) * 0.5, HALF_WIDTH)
    }

    #[must_use]
    pub fn warehouse_clearance(&self) -> DecorationClearance {
        let centre = self.warehouse_position().truncate() - self.axis.perp() * (OFFICE_DEPTH * 0.5);
        self.footprint(
            centre,
            STORE_WIDTH * 0.5 + EAVES_ALLOWANCE,
            (STORE_LENGTH + OFFICE_DEPTH) * 0.5 + EAVES_ALLOWANCE,
        )
    }

    fn footprint(&self, centre: Vec2, along: f32, across: f32) -> DecorationClearance {
        DecorationClearance {
            centre: centre.to_array(),
            half_extents: [along, across],
            yaw: self.axis.to_angle(),
        }
    }
}
