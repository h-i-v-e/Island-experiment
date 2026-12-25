//! Waterfront fitting against the final resident terrain.

use super::{Island, town_footpaths::PierAccess};
use crate::{
    DecorationClearance, ISLAND_WORLD_METRES, Mesh, Vec2,
    piers::{
        BreakwaterPlan, LighthouseSite, PierLayout, PierMeshes, PierWorks, build_pier_meshes,
        certify_berth, find_coastal_harbour_with_works, find_coastal_pier, find_coastal_work_pier,
        find_sheltered_harbour_with_works, survey_piers_with_works,
    },
};

const COAST_BOUNDS: [Vec2; 2] = [Vec2::ZERO, Vec2::splat(ISLAND_WORLD_METRES)];

pub(crate) struct CapitalPier {
    pub(crate) layout: PierLayout,
    pub(crate) meshes: PierMeshes,
    pub(crate) wall: Mesh,
    pub(crate) lighthouse: LighthouseSite,
    pub(crate) clearance: DecorationClearance,
    pub(crate) channel_waypoints: Vec<f32>,
    pub(crate) access_connected: bool,
}

impl Island {
    pub(crate) fn prepare_capital_pier(
        &mut self,
        centre: Vec2,
        mouth: Option<Vec2>,
        blockers: &[DecorationClearance],
    ) -> Result<Option<CapitalPier>, String> {
        let has_roads = self.terrain().has_road_coverage();
        let layouts =
            self.survey_capital_piers(centre, mouth, blockers, if has_roads { 4 } else { 1 });
        let mut candidates: Vec<_> = layouts
            .into_iter()
            .map(|layout| {
                let connected = self
                    .find_pier_access(layout.quay_road().truncate(), blockers)
                    .is_some();
                (layout, connected)
            })
            .collect();
        candidates.sort_by_key(|(_, connected)| !connected);
        for (layout, _) in candidates {
            if let Some((pier, breakwater)) = self.build_selected_pier(layout, blockers, None) {
                // The quay grade can refine the terrain. Trace against its final vertex indices.
                let access = self.find_pier_access(layout.quay_road().truncate(), blockers);
                return self.install_pier(pier, breakwater, access).map(Some);
            }
        }
        Ok(None)
    }

    pub(crate) fn prepare_coastal_fallback_pier(
        &mut self,
        centre: Vec2,
        blockers: &[DecorationClearance],
    ) -> Result<Option<CapitalPier>, String> {
        let mut candidates = Vec::new();
        find_coastal_work_pier(
            centre.x,
            0.,
            COAST_BOUNDS,
            &|point| self.pier_height(point),
            &self.pier_landing_allowed(None, blockers),
            &self.channel_cut_allowed(None, blockers),
            |layout, works| {
                if self.quay_site_clear(layout, blockers) {
                    candidates.push((layout, works));
                }
                candidates.len() == 4
            },
        );
        for (layout, works) in candidates {
            if let Some((pier, breakwater)) = self.build_selected_pier(layout, blockers, works) {
                let access = self.find_pier_access(pier.layout.quay_road().truncate(), blockers);
                return self.install_pier(pier, breakwater, access).map(Some);
            }
        }
        // A failed refined-bed check should still leave the natural coastline available.
        let found = find_coastal_pier(
            centre.x,
            0.,
            COAST_BOUNDS,
            &|point| self.pier_height(point),
            &self.pier_landing_allowed(None, blockers),
            |layout| {
                let height = |point| self.pier_height(point);
                (self.quay_site_clear(layout, blockers)
                    && certify_berth(layout, COAST_BOUNDS, &height, true)
                    && BreakwaterPlan::fit(&layout, COAST_BOUNDS, &height).is_some())
                .then_some(layout)
            },
        );
        let Some((pier, breakwater)) = found.and_then(|layout| self.build_natural_pier(layout))
        else {
            return Ok(None);
        };
        let access = self.find_pier_access(pier.layout.quay_road().truncate(), blockers);
        self.install_pier(pier, breakwater, access).map(Some)
    }

    pub(crate) fn prepare_coastal_harbour(
        &mut self,
        centre: Vec2,
        blockers: &[DecorationClearance],
    ) -> Result<Option<CapitalPier>, String> {
        self.prepare_harbour(centre, blockers, false)
    }

    /// Optional ports reserve the inlet before town grading. If there is no
    /// sheltered site, leave the terrain unchanged for the town's pier survey.
    pub(crate) fn prepare_sheltered_harbour(
        &mut self,
        centre: Vec2,
        blockers: &[DecorationClearance],
    ) -> Result<Option<CapitalPier>, String> {
        self.prepare_harbour(centre, blockers, true)
    }

    fn prepare_harbour(
        &mut self,
        centre: Vec2,
        blockers: &[DecorationClearance],
        sheltered_only: bool,
    ) -> Result<Option<CapitalPier>, String> {
        let mut candidates = Vec::new();
        {
            let height = |point| self.pier_height(point);
            let landing = self.pier_landing_allowed(None, blockers);
            let cut = self.channel_cut_allowed(None, blockers);
            let accept = |plan: crate::piers::HarbourPlan,
                          channel: Option<crate::piers::DredgedChannel>| {
                let dredged = |point| {
                    let bed = plan.bed_height(point, height(point)?);
                    Some(
                        channel
                            .as_ref()
                            .map_or(bed, |path| path.bed_height(point, bed)),
                    )
                };
                // Sound the wall foundations before paying for a terrain refinement.
                if !self.quay_site_clear(plan.layout, blockers)
                    || !plan.certify(&dredged)
                    || plan.wall_mesh(&dredged).is_none()
                {
                    return None;
                }
                candidates.push((plan, channel));
                (candidates.len() == 3).then_some(())
            };
            if sheltered_only {
                find_sheltered_harbour_with_works(
                    centre.x,
                    0.,
                    COAST_BOUNDS,
                    &height,
                    &landing,
                    &cut,
                    accept,
                );
            } else {
                find_coastal_harbour_with_works(
                    centre.x,
                    0.,
                    COAST_BOUNDS,
                    &height,
                    &landing,
                    &cut,
                    accept,
                );
            }
        }
        for (plan, channel) in candidates {
            let layout = plan.layout;
            let built = self.excavate_harbour_channel(plan, channel.as_ref(), |sample| {
                let height = |point| sample(point);
                if !plan.certify(&height) {
                    return None;
                }
                Some((
                    build_pier_meshes(&layout, &height)?,
                    plan.wall_mesh(&height)?,
                ))
            });
            let Some((mut meshes, wall)) = built.ok().flatten() else {
                continue;
            };
            let access = self.find_pier_access(layout.quay_road().truncate(), blockers);
            plan.append_wall_navigation(&mut meshes.navigation);
            let mut pier = self.pier_data(layout, meshes, wall, plan.lighthouse());
            if let Some(channel) = &channel {
                pier.channel_waypoints = harbour_waypoints(channel, layout);
            }
            let [left, right] = plan.wall_clearances();
            self.clear_settlement_ground(&[layout.quay_grading_clearance(), left, right])?;
            return Ok(Some(self.connect_pier(pier, access)));
        }
        Ok(None)
    }

    pub(crate) fn connect_starting_harbour_access(
        &mut self,
        blockers: &[DecorationClearance],
    ) -> bool {
        let Some(harbour) = &self.harbour else {
            return false;
        };
        let landing = harbour.layout.quay_road().truncate();
        if has_paved_landing(self.terrain(), landing) {
            return true;
        }
        let Some(access) = self.find_pier_access(landing, blockers) else {
            return false;
        };
        self.install_pier_access(access);
        true
    }

    fn install_pier(
        &mut self,
        pier: CapitalPier,
        breakwater: BreakwaterPlan,
        access: Option<PierAccess>,
    ) -> Result<CapitalPier, String> {
        self.clear_settlement_ground(&[pier.layout.quay_grading_clearance()])?;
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

    fn pier_data(
        &self,
        layout: PierLayout,
        meshes: PierMeshes,
        wall: Mesh,
        lighthouse: LighthouseSite,
    ) -> CapitalPier {
        CapitalPier {
            access_connected: has_paved_landing(self.terrain(), layout.quay_road().truncate()),
            clearance: layout.land_clearance(),
            layout,
            meshes,
            wall,
            lighthouse,
            channel_waypoints: Vec::new(),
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
        survey_piers_with_works(
            centre,
            COAST_BOUNDS,
            &height,
            &self.pier_landing_allowed(mouth, blockers),
            &self.channel_cut_allowed(mouth, blockers),
            &|layout| self.quay_site_clear(layout, blockers),
            limit,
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

    fn channel_cut_allowed<'a>(
        &'a self,
        mouth: Option<Vec2>,
        blockers: &'a [DecorationClearance],
    ) -> impl Fn(Vec2) -> bool + 'a {
        let clear_landing = self.pier_landing_allowed(mouth, blockers);
        move |point| clear_landing(point) && !self.terrain().paved_road_overlaps(point, point)
    }

    pub(crate) fn paved_capital_pier(&mut self, layout: PierLayout) -> Option<CapitalPier> {
        if !has_paved_landing(self.terrain(), layout.quay_road().truncate()) {
            return None;
        }
        let (pier, breakwater) = self.build_selected_pier(layout, &[], None)?;
        self.install_pier(pier, breakwater, None).ok()
    }

    fn build_selected_pier(
        &mut self,
        layout: PierLayout,
        blockers: &[DecorationClearance],
        surveyed: Option<PierWorks>,
    ) -> Option<(CapitalPier, BreakwaterPlan)> {
        if !self.quay_site_clear(layout, blockers) {
            return None;
        }
        if let Some(pier) = self.build_natural_pier(layout) {
            return Some(pier);
        }
        let works = surveyed.or_else(|| {
            PierWorks::survey(
                layout,
                COAST_BOUNDS,
                &|point| self.pier_height(point),
                &self.channel_cut_allowed(None, blockers),
            )
        })?;
        let (meshes, wall, breakwater) = self
            .excavate_pier_channel(layout, &works.channel, works.basin, |sample| {
                let height = |point| sample(point);
                if !certify_berth(layout, COAST_BOUNDS, &height, false) {
                    return None;
                }
                let (meshes, wall, breakwater) = pier_and_breakwater(layout, &height)?;
                breakwater
                    .clears_channel(&works.channel)
                    .then_some((meshes, wall, breakwater))
            })
            .ok()??;
        let mut pier = self.pier_data(layout, meshes, wall, breakwater.lighthouse());
        pier.channel_waypoints = channel_waypoints(&works.channel, layout.berth.position.z);
        Some((pier, breakwater))
    }

    fn build_natural_pier(&mut self, layout: PierLayout) -> Option<(CapitalPier, BreakwaterPlan)> {
        let height = |point| self.pier_height(point);
        if !certify_berth(layout, COAST_BOUNDS, &height, true) {
            return None;
        }
        let (meshes, wall, breakwater) = self
            .prepare_natural_quay(layout, |sample| {
                let height = |point| sample(point);
                if !certify_berth(layout, COAST_BOUNDS, &height, true) {
                    return None;
                }
                pier_and_breakwater(layout, &height)
            })
            .ok()??;
        Some((
            self.pier_data(layout, meshes, wall, breakwater.lighthouse()),
            breakwater,
        ))
    }

    fn pier_height(&self, point: Vec2) -> Option<f32> {
        self.terrain()
            .sample_accurate_surface(point / ISLAND_WORLD_METRES)
            .map(|hit| hit.position.z * ISLAND_WORLD_METRES)
    }
}

fn pier_and_breakwater(
    layout: PierLayout,
    height: &impl Fn(Vec2) -> Option<f32>,
) -> Option<(PierMeshes, Mesh, BreakwaterPlan)> {
    let mut meshes = build_pier_meshes(&layout, height)?;
    let breakwater = BreakwaterPlan::fit(&layout, COAST_BOUNDS, height)?;
    let wall = breakwater.mesh(height)?;
    breakwater.append_wall_navigation(&mut meshes.navigation);
    Some((meshes, wall, breakwater))
}

fn channel_waypoints(channel: &crate::piers::DredgedChannel, sea_level: f32) -> Vec<f32> {
    channel
        .release_waypoints()
        .iter()
        .flat_map(|point| [point.x, point.y, sea_level])
        .collect()
}

fn harbour_waypoints(channel: &crate::piers::DredgedChannel, layout: PierLayout) -> Vec<f32> {
    let basin = layout.berth.approach;
    basin
        .to_array()
        .into_iter()
        .chain(
            channel
                .release_waypoints()
                .iter()
                .flat_map(|point| [point.x, point.y, basin.z]),
        )
        .collect()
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

#[cfg(test)]
#[path = "coastal_harbour_survey.rs"]
mod coastal_harbour_survey;
