//! A colony changes a private copy of an ordinary island before any exports.
//! House foundations already fit the surveyed slopes. Only the streets need
//! earthworks. The path from the beach follows existing walkable triangles.
use super::{
    BinaryHeap, DecorationClearance, FOOTPATH_HALF_WIDTH_METRES, FootpathPaint,
    ISLAND_WORLD_METRES, Island, PAVEMENT_EDGE, Terrain, Vec2, Visit, WALKABLE_NORMAL_Z,
    footpath_segment, footpath_wear,
};
use crate::{roads::RoadNetwork, terrain::cart_tracks::CartTrackPlanner};
use serde::{Deserialize, Deserializer};
use std::collections::HashMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ColonyVillage {
    flag: Vec2,
    #[serde(default, deserialize_with = "optional_point")]
    landing: Option<Vec2>,
    #[serde(default, deserialize_with = "optional_point")]
    water: Option<Vec2>,
    roads: Option<RoadNetwork>,
    clearance: Vec<DecorationClearance>,
    foundations: Vec<DecorationClearance>,
}

// Unity serialises an absent float array as [].
fn optional_point<'de, D: Deserializer<'de>>(input: D) -> Result<Option<Vec2>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Point {
        Coordinates(Vec2),
        Empty([f32; 0]),
    }
    Ok(match Option::<Point>::deserialize(input)? {
        Some(Point::Coordinates(point)) => Some(point),
        Some(Point::Empty([])) | None => None,
    })
}

impl ColonyVillage {
    pub(crate) fn prepare(mut self, island: &mut Island) -> Result<(), String> {
        if island.coastal_strip.is_some() || island.terrain.has_road_coverage() {
            return Err("a colony requires an ordinary island before settlement grading".into());
        }
        if self.clearance.is_empty() || self.clearance.len() > 4096 || self.foundations.len() > 8192
        {
            return Err("invalid colony clearance or foundation count".into());
        }
        self.clearance
            .iter()
            .chain(&self.foundations)
            .try_for_each(DecorationClearance::validate)?;
        let roads = self.roads.take().unwrap_or_default();
        island.with_town_road_candidate(&roads, |graded| {
            self.check_site(graded)?;
            let route = self.access(graded)?;
            self.clear_approach(graded.terrain(), &route);
            // clear_settlement_ground validates all rectangles before removing
            // any owners. Nothing after that point can reject the candidate.
            graded.clear_settlement_ground(&self.clearance)?;
            paint_approach(&mut graded.terrain, route);
            Ok(Some(()))
        })?;
        Ok(())
    }

    fn clear_approach(&mut self, terrain: &Terrain, route: &[usize]) {
        let (Some(landing), Some(&first), Some(&last)) =
            (self.landing, route.first(), route.last())
        else {
            return;
        };
        // The search returns flag-to-beach vertex order. Include the two
        // partial faces at the ends so even a coarse beach stays passable.
        let point = |id: usize| terrain.vertices()[id].truncate() * ISLAND_WORLD_METRES;
        self.clearance
            .push(footpath_segment(self.flag, point(first)));
        self.clearance
            .extend(footpath_wear(terrain.vertices(), route));
        self.clearance.push(footpath_segment(point(last), landing));
    }

    fn check_site(&self, island: &Island) -> Result<(), String> {
        let terrain = island.terrain();
        for reserved in [self.water, self.landing].into_iter().flatten() {
            if !reserved.is_finite()
                || reserved.min_element() < 0.
                || reserved.max_element() > ISLAND_WORLD_METRES
                || terrain.road_corridor_overlaps(reserved - 2., reserved + 2.)
                || self
                    .foundations
                    .iter()
                    .any(|area| area.intersects_circle(reserved, 2.))
            {
                return Err("colony encroaches on its landing or water source".into());
            }
        }
        // Reject even a dry cut on a mixed land/sea face. A changed endpoint
        // would move the interpolated coast under a beached boat.
        let touches_grade = |mesh: &crate::Mesh, shore_only: bool| {
            mesh.triangles.chunks_exact(3).any(|face| {
                let [a, b, c] = [0, 1, 2].map(|i| mesh.vertices[face[i] as usize]);
                let shoreline = a.z.min(b.z).min(c.z) <= 0. && a.z.max(b.z).max(c.z) > 0.;
                (!shore_only || shoreline)
                    && terrain.road_corridor_overlaps(
                        a.min(b).min(c).truncate() * ISLAND_WORLD_METRES,
                        a.max(b).max(c).truncate() * ISLAND_WORLD_METRES,
                    )
            })
        };
        if touches_grade(terrain.mesh(), true) {
            return Err("colony road would disturb the shoreline".into());
        }
        // Confluences and bends can reach beyond the nominal channel widths.
        if touches_grade(island.river_mesh(), false) {
            return Err("colony road would disturb a river or lake".into());
        }
        Ok(())
    }

    fn access(&self, island: &Island) -> Result<Vec<usize>, String> {
        let terrain = island.terrain();
        let mut survey = CartTrackPlanner::new(island, &self.foundations);
        if !survey.clear_sign_ground(self.flag, 1.) || !walkable(terrain, self.flag) {
            return Err("colony flag needs clear, walkable ground".into());
        }
        let Some(landing) = self.landing else {
            return Ok(Vec::new());
        };
        if let Some(water) = self.water {
            survey.block_landing(&DecorationClearance {
                centre: water.to_array(),
                half_extents: [1.; 2],
                yaw: 0.,
            });
        }
        landing_route(terrain, &survey, landing, self.flag)
            .ok_or_else(|| "no dry walkable route from the landing to the colony flag".into())
    }
}

fn paint_approach(terrain: &mut Terrain, route: Vec<usize>) {
    if route.is_empty() {
        return;
    }
    let weights = route
        .into_iter()
        .filter(|&id| terrain.road_coverage_at(terrain.vertices()[id].truncate()) < PAVEMENT_EDGE)
        .map(|id| (id, 1.))
        .collect();
    terrain.footpaths = FootpathPaint::new(terrain.mesh(), &terrain.triangle_index, weights);
}

fn walkable(terrain: &Terrain, point: Vec2) -> bool {
    terrain
        .sample_accurate_surface(point / ISLAND_WORLD_METRES)
        .is_some_and(|hit| hit.position.z > 0. && hit.normal.z >= WALKABLE_NORMAL_Z)
}

/// The landing can be on the opposite shore. Expand only the triangles
/// reached by A* rather than materialising an island-wide navigation graph.
fn landing_route(
    terrain: &Terrain,
    survey: &CartTrackPlanner<'_>,
    landing: Vec2,
    flag: Vec2,
) -> Option<Vec<usize>> {
    if !walkable(terrain, landing) {
        return None;
    }
    let mesh = terrain.mesh();
    let xy = |id: usize| mesh.vertices[id].truncate() * ISLAND_WORLD_METRES;
    let (starts, _) = terrain.sample_triangle(landing / ISLAND_WORLD_METRES)?;
    let (ends, _) = terrain.sample_triangle(flag / ISLAND_WORLD_METRES)?;
    let mut frontier = BinaryHeap::new();
    let mut visits = HashMap::new();
    for id in starts {
        if mesh.vertices[id].z > 0. && survey.clear_footpath(landing, xy(id), 0.) {
            let distance = landing.distance(xy(id));
            visits.insert(id, (distance, None));
            frontier.push(Visit {
                id,
                cost: distance + xy(id).distance(flag),
            });
        }
    }
    while let Some(Visit { id, cost }) = frontier.pop() {
        let distance = visits[&id].0;
        let point = xy(id);
        if cost > distance + point.distance(flag) {
            continue;
        }
        if ends.contains(&id) && survey.clear_footpath(point, flag, FOOTPATH_HALF_WIDTH_METRES) {
            let mut path = vec![id];
            while let Some(parent) = visits[path.last()?].1 {
                path.push(parent);
            }
            return Some(path);
        }
        for next in neighbours(terrain, id) {
            let candidate =
                distance + mesh.vertices[id].distance(mesh.vertices[next]) * ISLAND_WORLD_METRES;
            if visits
                .get(&next)
                .is_some_and(|&(best, _)| candidate >= best)
                || !survey.clear_footpath(point, xy(next), FOOTPATH_HALF_WIDTH_METRES)
            {
                continue;
            }
            visits.insert(next, (candidate, Some(id)));
            frontier.push(Visit {
                id: next,
                cost: candidate + xy(next).distance(flag),
            });
        }
    }
    None
}

fn neighbours(terrain: &Terrain, id: usize) -> impl Iterator<Item = usize> + '_ {
    let mesh = terrain.mesh();
    terrain
        .triangle_index
        .candidates(mesh.vertices[id].truncate())
        .iter()
        .filter_map(move |&face| {
            let ids = [0, 1, 2].map(|i| mesh.triangles[face as usize * 3 + i] as usize);
            if !ids.contains(&id) {
                return None;
            }
            let [a, b, c] = ids.map(|index| mesh.vertices[index]);
            let normal = (b - a).cross(c - a).normalize_or_zero();
            (normal.z.abs() >= WALKABLE_NORMAL_Z).then_some(ids)
        })
        .flatten()
        .filter(move |&next| next != id && mesh.vertices[next].z > 0.)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ForestOptions, Mesh,
        roads::{RoadStation, RoadStrip},
    };

    fn site() -> ColonyVillage {
        ColonyVillage {
            flag: Vec2::new(660., 670.),
            landing: Some(Vec2::new(660., 735.)),
            water: None,
            roads: Some(RoadNetwork {
                strips: vec![RoadStrip {
                    source: 0,
                    start: 0,
                    end: 1,
                    half_width: 2.,
                    stations: [645., 675.]
                        .map(|x| RoadStation {
                            point: Vec2::new(x, 650.),
                            height: 39.,
                        })
                        .to_vec(),
                }],
                junctions: Vec::new(),
                shoulder: 2.,
            }),
            clearance: vec![DecorationClearance {
                centre: [660., 670.],
                half_extents: [5.; 2],
                yaw: 0.,
            }],
            foundations: Vec::new(),
        }
    }

    #[test]
    fn actual_water_mesh_protects_a_wide_join_and_blocks_a_disconnected_beach() {
        let mut island = Island::shared_forest_fixture(ForestOptions::default());
        for (y, diagnostic) in [(650., "river"), (705., "route")] {
            island.river_mesh = Mesh {
                vertices: [
                    Vec2::new(590., y - 3.),
                    Vec2::new(810., y - 3.),
                    Vec2::new(810., y + 3.),
                    Vec2::new(590., y + 3.),
                ]
                .map(|p| p.extend(41.) / ISLAND_WORLD_METRES)
                .to_vec(),
                triangles: vec![0, 1, 2, 0, 2, 3],
                ..Mesh::default()
            };
            let error = site().prepare(&mut island).unwrap_err();
            assert!(error.contains(diagnostic), "{error}");
            assert!(!island.terrain.has_road_coverage());
        }
    }
}
