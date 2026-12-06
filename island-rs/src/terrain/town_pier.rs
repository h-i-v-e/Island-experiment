//! Waterfront fitting against the final resident terrain.

use super::{Island, town_footpaths::PierAccess};
use crate::{
    DecorationClearance, ISLAND_WORLD_METRES, Mesh, Vec2,
    piers::{
        BreakwaterPlan, PierLayout, PierMeshes, build_pier_meshes, find_coastal_harbour,
        find_coastal_pier, survey_piers_where,
    },
};

const COAST_BOUNDS: [Vec2; 2] = [Vec2::ZERO, Vec2::splat(ISLAND_WORLD_METRES)];

pub(crate) struct CapitalPier {
    pub(crate) layout: PierLayout,
    pub(crate) meshes: PierMeshes,
    pub(crate) wall: Mesh,
    pub(crate) clearance: DecorationClearance,
    pub(crate) access_connected: bool,
}

impl Island {
    pub(crate) fn prepare_capital_pier(
        &mut self,
        centre: Vec2,
        mouth: Option<Vec2>,
        blockers: &[DecorationClearance],
    ) -> Result<Option<CapitalPier>, String> {
        let Some((layout, access)) = self.fit_capital_pier(centre, mouth, blockers) else {
            return Ok(None);
        };
        let Some((pier, breakwater)) = self.build_natural_pier(layout) else {
            return Ok(None);
        };
        self.install_natural_pier(pier, breakwater, access)
            .map(Some)
    }

    pub(crate) fn prepare_coastal_fallback_pier(
        &mut self,
        centre: Vec2,
        blockers: &[DecorationClearance],
    ) -> Result<Option<CapitalPier>, String> {
        let height = |point| self.pier_height(point);
        let found = find_coastal_pier(
            centre.x,
            0.,
            COAST_BOUNDS,
            &height,
            &self.pier_landing_allowed(None, blockers),
            |layout| self.build_natural_pier(layout),
        );
        let Some((pier, breakwater)) = found else {
            return Ok(None);
        };
        let access = self.find_pier_access(pier.layout.start.truncate(), blockers);
        self.install_natural_pier(pier, breakwater, access)
            .map(Some)
    }

    pub(crate) fn prepare_coastal_harbour(
        &mut self,
        centre: Vec2,
        blockers: &[DecorationClearance],
    ) -> Result<Option<CapitalPier>, String> {
        let height = |point| self.pier_height(point);
        let found = find_coastal_harbour(
            centre.x,
            0.,
            COAST_BOUNDS,
            &height,
            &self.pier_landing_allowed(None, blockers),
            |plan| {
                let dredged = |point| Some(plan.bed_height(point, height(point)?));
                let meshes = build_pier_meshes(&plan.layout, &dredged)?;
                let wall = plan.wall_mesh(&dredged)?;
                Some((plan, meshes, wall))
            },
        );
        let Some((plan, meshes, wall)) = found else {
            return Ok(None);
        };

        let layout = plan.layout;
        self.excavate_harbour(plan)?;
        let access = self.find_pier_access(layout.start.truncate(), blockers);
        let pier = self.pier_data(layout, meshes, wall);
        let [left, right] = plan.wall_clearances();
        self.clear_settlement_ground(&[pier.clearance, left, right])?;
        Ok(Some(self.connect_pier(pier, access)))
    }

    fn install_natural_pier(
        &mut self,
        pier: CapitalPier,
        breakwater: BreakwaterPlan,
        access: Option<PierAccess>,
    ) -> Result<CapitalPier, String> {
        self.clear_settlement_ground(&[pier.clearance])?;
        self.breakwater = Some(breakwater);
        Ok(self.connect_pier(pier, access))
    }

    fn connect_pier(&mut self, mut pier: CapitalPier, access: Option<PierAccess>) -> CapitalPier {
        if let Some(access) = access {
            self.install_pier_access(access);
            pier.access_connected = true;
        }
        pier
    }

    fn pier_data(&self, layout: PierLayout, meshes: PierMeshes, wall: Mesh) -> CapitalPier {
        CapitalPier {
            access_connected: has_paved_landing(self.terrain(), layout.start.truncate()),
            clearance: layout.land_clearance(),
            layout,
            meshes,
            wall,
        }
    }

    pub(crate) fn survey_capital_piers(
        &self,
        centre: Vec2,
        mouth: Option<Vec2>,
        blockers: &[DecorationClearance],
        limit: usize,
    ) -> Vec<PierLayout> {
        let height = |point| self.pier_height(point);
        survey_piers_where(
            centre,
            0.,
            COAST_BOUNDS,
            &height,
            &self.pier_landing_allowed(mouth, blockers),
            limit,
            |layout| BreakwaterPlan::fit(layout, COAST_BOUNDS, &height).is_some(),
        )
    }

    fn pier_landing_allowed<'a>(
        &self,
        mouth: Option<Vec2>,
        blockers: &'a [DecorationClearance],
    ) -> impl Fn(Vec2) -> bool + use<'a> {
        let protected = self.town_protected_terrain();
        let outlets: Vec<_> = self
            .rivers()
            .iter()
            .filter(|river| river.join.is_none())
            .filter_map(|river| river.nodes.last())
            .map(|node| node.position.truncate() * ISLAND_WORLD_METRES)
            .chain(mouth)
            .collect();
        move |point: Vec2| {
            !outlets
                .iter()
                .any(|p| p.distance_squared(point) < 12. * 12.)
                && !blockers
                    .iter()
                    .any(|area| area.intersects_circle(point, 3.))
                && !protected.iter().any(|area| {
                    point.cmpge(Vec2::from_array(area.min) - 2.5).all()
                        && point.cmple(Vec2::from_array(area.max) + 2.5).all()
                })
        }
    }

    fn fit_capital_pier(
        &self,
        centre: Vec2,
        mouth: Option<Vec2>,
        blockers: &[DecorationClearance],
    ) -> Option<(PierLayout, Option<PierAccess>)> {
        let has_roads = self.terrain().has_road_coverage();
        let layouts =
            self.survey_capital_piers(centre, mouth, blockers, if has_roads { 4 } else { 1 });
        let &first = layouts.first()?;
        let (layout, access) = layouts
            .into_iter()
            .find_map(|layout| {
                Some((
                    layout,
                    Some(self.find_pier_access(layout.start.truncate(), blockers)?),
                ))
            })
            .unwrap_or((first, None));
        Some((layout, access))
    }

    pub(crate) fn paved_capital_pier(&mut self, layout: PierLayout) -> Option<CapitalPier> {
        if !has_paved_landing(self.terrain(), layout.start.truncate()) {
            return None;
        }
        let (pier, breakwater) = self.build_natural_pier(layout)?;
        self.breakwater = Some(breakwater);
        Some(pier)
    }

    fn build_natural_pier(&self, layout: PierLayout) -> Option<(CapitalPier, BreakwaterPlan)> {
        let height = |point| self.pier_height(point);
        let meshes = build_pier_meshes(&layout, &height)?;
        let breakwater = BreakwaterPlan::fit(&layout, COAST_BOUNDS, &height)?;
        let wall = breakwater.mesh(&height)?;
        Some((self.pier_data(layout, meshes, wall), breakwater))
    }

    fn pier_height(&self, point: Vec2) -> Option<f32> {
        self.terrain()
            .sample_accurate_surface(point / ISLAND_WORLD_METRES)
            .map(|hit| hit.position.z * ISLAND_WORLD_METRES)
    }
}

fn has_paved_landing(terrain: &super::Terrain, landing: Vec2) -> bool {
    // Road paint fades to dirt at an open end. Check the physical pavement
    // with a small tolerance for rounding at the shared landing instead.
    const LANDING_TOLERANCE: f32 = 0.01;
    terrain.paved_road_overlaps(landing - LANDING_TOLERANCE, landing + LANDING_TOLERANCE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ForestOptions,
        roads::{RoadNetwork, RoadStation, RoadStrip},
    };

    #[test]
    fn open_pavement_edge_accepts_a_pier_despite_material_falloff() {
        let mut island = Island::shared_forest_fixture(ForestOptions::default());
        let landing = Vec2::new(675., 665.);
        let start = Vec2::new(645., 650.);
        let station = |point| RoadStation { point, height: 39. };
        island
            .apply_town_roads(&RoadNetwork {
                strips: vec![RoadStrip {
                    source: 0,
                    start: 0,
                    end: 1,
                    half_width: 2.,
                    stations: vec![station(start), station(landing)],
                }],
                junctions: Vec::new(),
                shoulder: 2.,
            })
            .unwrap();
        let terrain = island.terrain();
        let forward = (landing - start).normalize();
        let on_join = landing + forward * 0.002;
        assert!(terrain.road_coverage_at(on_join / ISLAND_WORLD_METRES) < 0.5);
        assert!(has_paved_landing(terrain, on_join));
        assert!(!has_paved_landing(terrain, landing + forward * 0.25));
    }
}
