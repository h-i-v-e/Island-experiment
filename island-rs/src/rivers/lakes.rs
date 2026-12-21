use std::{collections::HashMap, iter::successors};

use super::{
    Adjacency, BinaryHeap, ISLAND_WORLD_METRES, MAXIMUM_RIVER_BANK_BLEND_WIDTH, Mesh,
    RIVER_SURFACE_OFFSET, River, RiverOwnerKey, RouteState, Vec2, Vec3, WaterBed, surface,
};

mod estuary;

const MINIMUM_LAKE_DEPTH: f32 = 1.0 / ISLAND_WORLD_METRES;
const MINIMUM_LAKE_RIVER_RUN: f32 = 12.0 / ISLAND_WORLD_METRES;
const MINIMUM_LAKE_AREA: f64 = 500.0 / (ISLAND_WORLD_METRES as f64 * ISLAND_WORLD_METRES as f64);
const NO_RECEIVER: usize = usize::MAX;

#[derive(Clone, Debug, Default)]
pub(super) struct Lakes {
    pub(super) vertex_lake: Vec<Option<usize>>,
    pub(super) lakes: Vec<Lake>,
}

#[derive(Clone, Debug)]
pub(super) struct Lake {
    pub(super) outlet: usize,
    pub(super) level: f32,
    pub(super) route: Vec<usize>,
}

pub(super) struct LakeChannels {
    pub(super) visible: Vec<u8>,
    pub(super) heights: Vec<f32>,
    pub(super) uv: Vec<Vec2>,
    pub(super) owners: Vec<Option<RiverOwnerKey>>,
}

pub(crate) struct LakeWater {
    lakes: Lakes,
    channels: LakeChannels,
    ocean: Vec<bool>,
}

struct SpillGate {
    point: Vec2,
    downstream: Vec2,
}

impl SpillGate {
    fn at(terrain: &Mesh, rivers: &[River], outlet: usize) -> Option<Self> {
        let pair = rivers
            .iter()
            .filter_map(|river| river.nodes.get(..2))
            .find(|pair| pair[0].vertex == outlet)?;
        let point = terrain.vertices[outlet].truncate();
        let next = terrain.vertices[pair[1].vertex].truncate();
        Some(Self {
            point,
            downstream: (next - point).try_normalize()?,
        })
    }

    fn blocks(&self, xy: Vec2) -> bool {
        let offset = xy - self.point;
        offset.length_squared() < (2.0 * MAXIMUM_RIVER_BANK_BLEND_WIDTH).powi(2)
            && offset.dot(self.downstream) > 0.0
    }
}

struct FinishedBanks<'a> {
    terrain: &'a Mesh,
    adjacency: &'a Adjacency,
    perimeter: &'a [bool],
    channels: &'a LakeChannels,
    gates: Vec<Option<SpillGate>>,
}

impl FinishedBanks<'_> {
    fn permits_lake(&self, vertex: usize, basin: usize, level: f32) -> bool {
        let point = self.terrain.vertices[vertex];
        point.z < level
            && !self.gates[basin]
                .as_ref()
                .is_some_and(|gate| gate.blocks(point.truncate()))
            && !self.channels.visible.get(vertex).is_some_and(|&visible| {
                visible != 0 && self.channels.heights[vertex] > level + RIVER_SURFACE_OFFSET
            })
    }
}

impl LakeWater {
    pub(super) fn new(lakes: Lakes, channels: LakeChannels) -> Self {
        Self {
            lakes,
            channels,
            ocean: Vec::new(),
        }
    }

    pub(crate) fn finish_banks(
        &mut self,
        terrain: &mut Mesh,
        rivers: &[River],
        coastal_strip: bool,
        estuary_protected: &[bool],
    ) -> Vec<bool> {
        if !self.channels.visible.iter().any(|&value| value != 0) && self.lakes.lakes.is_empty() {
            return Vec::new();
        }
        let adjacency = terrain.adjacency();
        let perimeter = terrain.perimeter_mask();
        let mut ocean = estuary::connected_ocean(terrain, &adjacency, &perimeter, coastal_strip);
        if self.lakes.lakes.is_empty() {
            self.ocean = ocean;
            return Vec::new();
        }
        debug_assert_eq!(estuary_protected.len(), terrain.vertices.len());
        let original_members: Vec<_> = self
            .lakes
            .vertex_lake
            .iter()
            .enumerate()
            .filter_map(|(vertex, &basin)| basin.map(|basin| (vertex, basin)))
            .collect();
        self.lakes.vertex_lake.resize(terrain.vertices.len(), None);
        let banks = FinishedBanks {
            terrain,
            adjacency: &adjacency,
            perimeter: &perimeter,
            channels: &self.channels,
            gates: self
                .lakes
                .lakes
                .iter()
                .map(|lake| SpillGate::at(terrain, rivers, lake.outlet))
                .collect(),
        };
        follow_finished_banks(
            &mut self.lakes.vertex_lake,
            &self.lakes.lakes,
            &banks,
            &ocean,
            estuary_protected,
        );
        let estuaries = estuary::take_open_basins(
            &mut self.lakes,
            &banks,
            &ocean,
            &original_members,
            estuary_protected,
        );
        if Self::lower_estuary_bed(terrain, &estuaries) {
            estuary::extend_ocean(terrain, &adjacency, &estuaries, &mut ocean);
        }
        for (membership, &sea) in self.lakes.vertex_lake.iter_mut().zip(&ocean) {
            if sea {
                *membership = None;
            }
        }
        for (height, &cut) in self.channels.heights.iter_mut().zip(&estuaries) {
            if cut {
                *height = height.min(0.0);
            }
        }
        self.ocean = ocean;
        estuaries
    }

    pub(crate) fn has_lakes(&self) -> bool {
        !self.lakes.lakes.is_empty()
    }

    pub(crate) fn open_ocean(
        terrain: &Mesh,
        adjacency: &Adjacency,
        coastal_strip: bool,
    ) -> Vec<bool> {
        estuary::connected_ocean(terrain, adjacency, &terrain.perimeter_mask(), coastal_strip)
    }

    pub(crate) fn lower_estuary_bed(terrain: &mut Mesh, estuaries: &[bool]) -> bool {
        estuary::lower_bed(terrain, estuaries)
    }

    pub(crate) fn build(
        self,
        terrain: &Mesh,
        rivers: &[River],
        river_bed: &mut [bool],
        water_bed: &mut WaterBed,
    ) -> (Mesh, Mesh, Vec<bool>) {
        let Self {
            lakes,
            mut channels,
            ocean,
        } = self;
        for (bed, lake) in river_bed.iter_mut().zip(&lakes.vertex_lake) {
            *bed |= lake.is_some();
        }
        channels.trim_seaward(rivers, &ocean);
        let vertex_count = terrain.vertices.len();
        // The coastal support pass can append vertices outside the channel.
        channels.visible.resize(vertex_count, 0);
        channels.heights.resize(vertex_count, 0.0);
        channels.uv.resize(vertex_count, Vec2::ZERO);
        if lakes.lakes.is_empty() {
            let river = surface::build_water_faces(
                terrain,
                &channels.visible,
                &channels.heights,
                &channels.uv,
                surface::WaterFaceMasks {
                    ocean: &ocean,
                    ..surface::WaterFaceMasks::default()
                },
                water_bed,
            );
            return (river, Mesh::default(), Vec::new());
        }
        let mut lake_faces = vec![false; terrain.triangles.len() / 3];
        let mut shared_levels = vec![None; vertex_count];
        for (index, face) in lakes.faces(terrain) {
            lake_faces[index] = true;
            let level = lakes.lakes[face.basin].level;
            for vertex in face.vertices {
                if is_excluded(&ocean, vertex) {
                    continue;
                }
                // Both materials meet at the same height along the shared
                // terrain edge, with the same dry-bank intersection.
                channels.heights[vertex] = level;
                shared_levels[vertex] = Some(level);
            }
        }
        let join_faces = channels.extend_joins(terrain, &lake_faces, &shared_levels);
        let mut shoreline = vec![false; vertex_count];
        for (face, indices) in terrain.triangles.chunks_exact(3).enumerate() {
            let ids = [indices[0], indices[1], indices[2]].map(|i| i as usize);
            if join_faces[face]
                || (lake_faces[face]
                    && ids.iter().any(|&i| {
                        shared_levels[i].is_some_and(|level| terrain.vertices[i].z >= level)
                    }))
            {
                for i in ids {
                    shoreline[i] = true;
                }
            }
        }
        let river = surface::build_water_faces(
            terrain,
            &channels.visible,
            &channels.heights,
            &channels.uv,
            surface::WaterFaceMasks {
                excluded: &lake_faces,
                joins: &join_faces,
                ocean: &ocean,
            },
            water_bed,
        );
        (
            river,
            lakes.build_surface(terrain, &ocean, water_bed),
            shoreline,
        )
    }
}

impl LakeChannels {
    fn trim_seaward(&mut self, rivers: &[River], ocean: &[bool]) {
        if ocean.is_empty() || self.owners.is_empty() {
            return;
        }
        let ends: Vec<_> = rivers
            .iter()
            .map(|river| {
                river
                    .nodes
                    .iter()
                    .position(|node| ocean.get(node.vertex) == Some(&true))
            })
            .collect();
        for (visible, owner) in self.visible.iter_mut().zip(&self.owners) {
            if let Some(key) = owner
                && ends[key.river as usize].is_some_and(|end| key.node as usize > end)
            {
                *visible = 0;
            }
        }
    }

    fn extend_joins(
        &mut self,
        terrain: &Mesh,
        lake_faces: &[bool],
        levels: &[Option<f32>],
    ) -> Vec<bool> {
        let mut river_vertices = vec![false; terrain.vertices.len()];
        let mut joins = vec![false; lake_faces.len()];
        for (face, indices) in terrain.triangles.chunks_exact(3).enumerate() {
            if lake_faces[face] {
                continue;
            }
            let ids = [indices[0], indices[1], indices[2]].map(|i| i as usize);
            if ids.iter().all(|&i| self.visible[i] != 0) {
                for i in ids {
                    river_vertices[i] = true;
                }
            }
            joins[face] = ids
                .iter()
                .any(|&i| levels[i].is_some_and(|level| level > terrain.vertices[i].z));
        }
        // The spill can cut across the lateral bank apron outside the old
        // river footprint. Continue every open edge into that terrain fan,
        // ending on actual ground where the river field has no coverage.
        for (face, indices) in terrain.triangles.chunks_exact(3).enumerate() {
            if joins[face] {
                for &i in indices {
                    let i = i as usize;
                    if levels[i].is_none() && !river_vertices[i] {
                        self.heights[i] = terrain.vertices[i].z;
                    }
                }
            }
        }
        joins
    }
}

struct Basin {
    anchor: usize,
    level: f32,
    touches_exclusion: bool,
    has_river_reach: bool,
    area: f64,
}

pub(super) fn detect(
    terrain: &Mesh,
    adjacency: &Adjacency,
    rivers: &[River],
    ocean: &[bool],
    channel_excluded: &[bool],
    lake_excluded: &[bool],
    perimeter: &[bool],
) -> Lakes {
    let raised_vertices = || {
        rivers
            .iter()
            .flat_map(|river| &river.nodes)
            .filter_map(|node| {
                (!ocean[node.vertex]
                    && node.surface - terrain.vertices[node.vertex].z >= MINIMUM_LAKE_DEPTH)
                    .then_some(node.vertex)
            })
    };
    if raised_vertices().next().is_none() || !ocean.iter().any(|&sea| sea) {
        return Lakes::default();
    }

    let escape = EscapeRoutes::new(terrain, adjacency, ocean);
    let mut membership = vec![None; terrain.vertices.len()];
    let mut basins = Vec::new();
    let mut pending = Vec::new();
    for anchor in raised_vertices() {
        let level = escape.levels[anchor];
        if membership[anchor].is_some()
            || !level.is_finite()
            || level <= 0.0
            || level - terrain.vertices[anchor].z < MINIMUM_LAKE_DEPTH
        {
            continue;
        }
        let basin = basins.len();
        membership[anchor] = Some(basin);
        pending.push(anchor);
        let mut touches_exclusion = false;
        while let Some(vertex) = pending.pop() {
            touches_exclusion |=
                ocean[vertex] || perimeter[vertex] || is_excluded(lake_excluded, vertex);
            for &next in &adjacency[vertex] {
                if membership[next].is_none() && terrain.vertices[next].z < level {
                    membership[next] = Some(basin);
                    pending.push(next);
                }
            }
        }
        basins.push(Basin {
            anchor,
            level,
            touches_exclusion,
            has_river_reach: false,
            area: 0.0,
        });
    }
    if basins.is_empty() {
        return Lakes::default();
    }
    assign_river_reaches(terrain, rivers, &membership, &mut basins);
    assign_areas(terrain, &membership, &mut basins);

    let mut lakes = Vec::new();
    // Many lake routes can share a long downstream stem. Bound total work
    // spent traversing and materializing those repeated receiver paths.
    let mut route_budget = terrain.vertices.len().saturating_mul(2);
    let accepted: Vec<_> = basins
        .into_iter()
        .enumerate()
        .map(|(id, basin)| {
            if basin.area < MINIMUM_LAKE_AREA {
                return None;
            }
            let route = escape.overflow(
                basin.anchor,
                id,
                &membership,
                ocean,
                channel_excluded,
                &mut route_budget,
            )?;
            let lake = lakes.len();
            lakes.push(Lake {
                outlet: route[0],
                level: basin.level,
                route,
            });
            Some(lake)
        })
        .collect();
    if lakes.is_empty() {
        return Lakes::default();
    }
    for basin in &mut membership {
        *basin = basin.and_then(|id| accepted[id]);
    }
    Lakes {
        vertex_lake: membership,
        lakes,
    }
}

struct EscapeRoutes {
    levels: Vec<f32>,
    receivers: Vec<usize>,
}

impl EscapeRoutes {
    fn new(terrain: &Mesh, adjacency: &Adjacency, ocean: &[bool]) -> Self {
        let mut levels = vec![f32::INFINITY; terrain.vertices.len()];
        let mut receivers = vec![NO_RECEIVER; terrain.vertices.len()];
        let mut frontier = BinaryHeap::new();
        for (vertex, &sea) in ocean.iter().enumerate() {
            if sea {
                levels[vertex] = 0.0;
                if adjacency[vertex].iter().any(|&next| !ocean[next]) {
                    frontier.push(RouteState { cost: 0.0, vertex });
                }
            }
        }
        while let Some(RouteState { cost, vertex }) = frontier.pop() {
            // All incoming edges use the same destination elevation. The
            // cheapest settled neighbour therefore gives the final cost.
            for &next in &adjacency[vertex] {
                if !levels[next].is_finite() {
                    let spill = cost.max(terrain.vertices[next].z);
                    levels[next] = spill;
                    receivers[next] = vertex;
                    frontier.push(RouteState {
                        cost: spill,
                        vertex: next,
                    });
                }
            }
        }
        Self { levels, receivers }
    }

    fn overflow(
        &self,
        anchor: usize,
        basin: usize,
        membership: &[Option<usize>],
        ocean: &[bool],
        excluded: &[bool],
        budget: &mut usize,
    ) -> Option<Vec<usize>> {
        let receivers = successors(Some(anchor), |&vertex| {
            let receiver = self.receivers[vertex];
            (receiver != NO_RECEIVER).then_some(receiver)
        });
        let mut route = Vec::new();
        for vertex in receivers.take(*budget) {
            *budget -= 1;
            if membership[vertex] == Some(basin) {
                // Resolve equal-height sill alternatives to the last exit in
                // the receiver forest, so overflow never returns to this lake.
                route.clear();
            } else {
                route.push(vertex);
            }
        }
        route.last().filter(|&&vertex| ocean[vertex])?;
        let crosses_exclusion = route[..route.len() - 1]
            .iter()
            .any(|&vertex| is_excluded(excluded, vertex));
        (!crosses_exclusion).then_some(route)
    }
}

fn is_excluded(excluded: &[bool], vertex: usize) -> bool {
    excluded.get(vertex).copied().unwrap_or(false)
}

fn assign_river_reaches(
    terrain: &Mesh,
    rivers: &[River],
    membership: &[Option<usize>],
    basins: &mut [Basin],
) {
    for river in rivers {
        let mut run = 0.0;
        for pair in river.nodes.windows(2) {
            let [first, next] = [pair[0].vertex, pair[1].vertex];
            let Some(basin) = membership[first].filter(|_| membership[first] == membership[next])
            else {
                run = 0.0;
                continue;
            };
            run += terrain.vertices[first]
                .truncate()
                .distance(terrain.vertices[next].truncate());
            basins[basin].has_river_reach |= run >= MINIMUM_LAKE_RIVER_RUN;
        }
    }
}

fn assign_areas(terrain: &Mesh, membership: &[Option<usize>], basins: &mut [Basin]) {
    if !basins
        .iter()
        .any(|basin| basin.has_river_reach && !basin.touches_exclusion)
    {
        return;
    }
    for face in lake_faces(terrain, membership) {
        let basin = &mut basins[face.basin];
        if basin.has_river_reach && !basin.touches_exclusion && basin.area < MINIMUM_LAKE_AREA {
            basin.area += face.area(terrain, basin.level);
        }
    }
}

struct LakeFace {
    vertices: [usize; 3],
    basin: usize,
}

fn lake_faces<'a>(
    terrain: &'a Mesh,
    membership: &'a [Option<usize>],
) -> impl Iterator<Item = LakeFace> + 'a {
    terrain.triangles.chunks_exact(3).filter_map(|face| {
        let vertices = [face[0] as usize, face[1] as usize, face[2] as usize];
        let basin = vertices.iter().find_map(|&vertex| membership[vertex])?;
        Some(LakeFace { vertices, basin })
    })
}

fn shore_intersection(terrain: &Mesh, from: usize, to: usize, level: f32) -> Vec2 {
    clip_shore(terrain, from, to, level, &mut WaterBed::default())
}

fn clip_shore(terrain: &Mesh, from: usize, to: usize, level: f32, bed: &mut WaterBed) -> Vec2 {
    // Read the edge in the same direction from either face so shared
    // contacts round to identical projected positions.
    let [first, next] = [from.min(to), from.max(to)];
    let [a, b] = [terrain.vertices[first], terrain.vertices[next]];
    let t = (level - a.z) / (b.z - a.z);
    if t <= 0.0 {
        return a.truncate();
    }
    if t >= 1.0 {
        return b.truncate();
    }
    bed.contact(terrain, [first as u32, next as u32], t, level)
        .truncate()
}

impl LakeFace {
    fn polygon(
        &self,
        terrain: &Mesh,
        level: f32,
        bounds_ocean: bool,
        bed: &mut WaterBed,
    ) -> ([Vec2; 5], usize) {
        let mut corners = [Vec2::ZERO; 5];
        let mut count = 0;
        for (edge, &from) in self.vertices.iter().enumerate() {
            let to = self.vertices[(edge + 1) % 3];
            let point = terrain.vertices[from];
            let to_height = terrain.vertices[to].z;
            if point.z < level && (!bounds_ocean || point.z > 0.0) {
                corners[count] = point.truncate();
                count += 1;
            }
            // Keep the corners in edge order when both planes cross a side.
            let lower = (bounds_ocean && (point.z > 0.0) != (to_height > 0.0)).then_some(0.0);
            let upper = ((point.z < level) != (to_height < level)).then_some(level);
            let mut levels = [lower, upper];
            if to_height < point.z {
                levels.reverse();
            }
            for threshold in levels.into_iter().flatten() {
                corners[count] = clip_shore(terrain, from, to, threshold, bed);
                count += 1;
            }
        }
        (corners, count)
    }

    fn area(&self, terrain: &Mesh, level: f32) -> f64 {
        let (corners, count) = self.polygon(terrain, level, false, &mut WaterBed::default());
        corners[1..count]
            .windows(2)
            .map(|edge| projected_area([corners[0], edge[0], edge[1]]).max(0.0))
            .sum()
    }
}

fn projected_area(face: [Vec2; 3]) -> f64 {
    let [a, b, c] = face.map(|corner| corner.as_dvec2());
    (b - a).perp_dot(c - a) * 0.5
}

fn follow_finished_banks(
    membership: &mut [Option<usize>],
    lakes: &[Lake],
    banks: &FinishedBanks<'_>,
    ocean: &[bool],
    protected: &[bool],
) {
    let mut pending = Vec::new();
    for (vertex, (membership, point)) in membership
        .iter_mut()
        .zip(&banks.terrain.vertices)
        .enumerate()
    {
        if let Some(lake) = *membership {
            if point.z < lakes[lake].level
                && !banks.perimeter[vertex]
                && !is_excluded(protected, vertex)
            {
                pending.push((vertex, lake));
                if !is_excluded(ocean, vertex) {
                    continue;
                }
            }
            *membership = None;
        }
    }
    while let Some((vertex, lake)) = pending.pop() {
        let level = lakes[lake].level;
        for &next in &banks.adjacency[vertex] {
            if membership[next].is_some()
                || banks.perimeter[next]
                || is_excluded(ocean, next)
                || is_excluded(protected, next)
                || !banks.permits_lake(next, lake, level)
            {
                continue;
            }
            membership[next] = Some(lake);
            pending.push((next, lake));
        }
    }
}

impl Lakes {
    pub(super) fn shore_segments<'a>(
        &'a self,
        terrain: &'a Mesh,
    ) -> impl Iterator<Item = [Vec2; 2]> + 'a {
        self.faces(terrain).filter_map(|(_, face)| {
            let level = self.lakes[face.basin].level;
            let mut crossings = (0..3).filter_map(|edge| {
                let from = face.vertices[edge];
                let to = face.vertices[(edge + 1) % 3];
                let crosses =
                    (terrain.vertices[from].z < level) != (terrain.vertices[to].z < level);
                crosses.then(|| shore_intersection(terrain, from, to, level))
            });
            Some([crossings.next()?, crossings.next()?])
        })
    }

    fn faces<'a>(&'a self, terrain: &'a Mesh) -> impl Iterator<Item = (usize, LakeFace)> + 'a {
        terrain
            .triangles
            .chunks_exact(3)
            .enumerate()
            .filter_map(|(index, face)| {
                let vertices = [face[0] as usize, face[1] as usize, face[2] as usize];
                let basin = vertices
                    .iter()
                    .find_map(|&vertex| self.vertex_lake[vertex])?;
                Some((index, LakeFace { vertices, basin }))
            })
    }

    fn build_surface(&self, terrain: &Mesh, ocean: &[bool], water_bed: &mut WaterBed) -> Mesh {
        let mut mesh = Mesh::default();
        if self.lakes.is_empty() {
            return mesh;
        }
        let mut vertices = HashMap::new();
        for (_, face) in self.faces(terrain) {
            let level = self.lakes[face.basin].level;
            let bounds_ocean = face
                .vertices
                .iter()
                .any(|&vertex| is_excluded(ocean, vertex));
            let (corners, count) = face.polygon(terrain, level, bounds_ocean, water_bed);
            if count < 3 {
                continue;
            }
            let previous = mesh.triangles.len();
            for edge in corners[1..count].windows(2) {
                let triangle = [corners[0], edge[0], edge[1]];
                if projected_area(triangle) > 0.0 {
                    mesh.triangles.extend(triangle.map(|point| {
                        let key = (face.basin, point.to_array().map(f32::to_bits));
                        *vertices.entry(key).or_insert_with(|| {
                            let vertex =
                                u32::try_from(mesh.vertices.len()).expect("bounded lake mesh");
                            mesh.vertices.push(point.extend(level));
                            mesh.normals.push(Vec3::Z);
                            mesh.uv.push(Vec2::ZERO);
                            vertex
                        })
                    }));
                }
            }
            if mesh.triangles.len() > previous && !water_bed.wet.is_empty() {
                for i in face.vertices {
                    water_bed.wet[i] |= terrain.vertices[i].z <= level;
                }
            }
        }
        mesh
    }
}

#[cfg(test)]
mod tests {
    use super::super::{RiverNetwork, RiverNode};
    use super::*;

    #[test]
    fn lake_backwater_survives_late_feeder_profile_changes() {
        let level = 5.0 / ISLAND_WORLD_METRES;
        let nodes = [6.0, 4.0, 3.0]
            .into_iter()
            .enumerate()
            .map(|(vertex, elevation)| RiverNode {
                vertex,
                flow: 1,
                surface: elevation / ISLAND_WORLD_METRES,
                position: Vec3::ZERO,
            })
            .collect();
        let mut network = RiverNetwork {
            rivers: vec![River { nodes, join: None }],
            join_vertices: vec![None],
            waterfalls: vec![vec![true, true]],
            river_mesh_ends: vec![None],
            max_flow: 1,
            max_height: 1.0,
            ocean: vec![false; 3],
            perimeter: vec![false; 3],
            cross_sections: Vec::new(),
            lakes: Lakes {
                vertex_lake: vec![None, None, Some(0)],
                lakes: vec![Lake {
                    outlet: 3,
                    level,
                    route: vec![],
                }],
            },
        };
        network.reconcile_confluence_profiles();
        let inlet = &network.rivers[0].nodes;
        assert!(inlet[0].surface > level);
        assert_eq!(inlet[1].surface.to_bits(), level.to_bits());
        assert_eq!(inlet[2].surface.to_bits(), level.to_bits());
        assert_eq!(network.waterfalls[0], [true, false]);
    }

    #[test]
    fn lake_free_river_uses_the_finished_sea_cutoff() {
        let mut terrain = Mesh {
            vertices: vec![
                Vec3::new(0.0, 0.0, -0.001),
                Vec3::new(1.0, 0.0, -0.001),
                Vec3::new(0.5, 1.0, 0.001),
            ],
            triangles: vec![0, 1, 2],
            ..Mesh::default()
        };
        let mut water = LakeWater::new(
            Lakes::default(),
            LakeChannels {
                visible: vec![1; 3],
                heights: vec![0.002; 3],
                uv: vec![Vec2::ZERO; 3],
                owners: Vec::new(),
            },
        );
        water.finish_banks(&mut terrain, &[], true, &[]);
        let (river, lake, _) = water.build(&terrain, &[], &mut [false; 3], &mut WaterBed::new(3));
        assert!(!river.triangles.is_empty());
        assert!(lake.triangles.is_empty());
        assert!(river.vertices.iter().all(|point| point.y >= 0.5));
    }

    #[test]
    fn lake_shore_splits_both_incident_faces_without_moving_the_smoothed_bank() {
        let mut terrain = Mesh {
            vertices: vec![
                Vec3::new(0.1, 0.1, 0.01),
                Vec3::new(0.2, 0.1, 0.04),
                Vec3::new(0.1, 0.2, 0.012),
                Vec3::new(0.2, 0.2, 0.03),
            ],
            triangles: vec![0, 1, 2, 1, 3, 2],
            ..Mesh::default()
        };
        let original = terrain.vertices.clone();
        let level = 0.021;
        let lakes = Lakes {
            vertex_lake: vec![Some(0), None, Some(0), None],
            lakes: vec![Lake {
                outlet: 0,
                level,
                route: vec![],
            }],
        };
        let mut bed = WaterBed::new(4);
        let lake = lakes.build_surface(&terrain, &[], &mut bed);
        let (wet, splits) = bed.split_banks(&mut terrain);
        assert_eq!(&terrain.vertices[..4], &original);
        assert_eq!(splits.len(), 3, "the shared diagonal has a single cut");
        assert_eq!(wet, [true, false, true, false, true, true, true]);
        for point in &terrain.vertices[4..] {
            assert!(lake.vertices.contains(point));
        }
        for face in terrain.triangles.chunks_exact(3) {
            let ids = [face[0], face[1], face[2]].map(|i| i as usize);
            let points = ids.map(|i| terrain.vertices[i]);
            assert!(projected_area(points.map(Vec3::truncate)) > 0.0);
            if points.iter().any(|p| p.z < level) {
                assert!(ids.iter().all(|&i| wet[i]));
                assert!(points.iter().all(|p| p.z <= level));
            } else {
                assert!(ids.iter().any(|&i| !wet[i]));
            }
        }
    }

    #[test]
    fn finished_lake_backfills_low_feeder_and_shares_the_open_spill_edge() {
        let width = 8;
        let at = |x: usize, y: usize| y * width + x;
        let metres = 1.0 / ISLAND_WORLD_METRES;
        let level = 5.0 * metres;
        let mut terrain = Mesh::default();
        for y in 0..5 {
            for x in 0..width {
                let z = if y != 2 || x == 0 || x == 7 { 7.0 } else { 2.0 };
                terrain
                    .vertices
                    .push(Vec3::new(x as f32 * 2.0, y as f32 * 2.0, z) * metres);
                if x > 0 && y > 0 {
                    let [a, b, c, d] = [at(x - 1, y - 1), at(x, y - 1), at(x - 1, y), at(x, y)];
                    terrain
                        .triangles
                        .extend([a, b, c, b, d, c].map(|index| index as u32));
                }
            }
        }
        let outlet = at(4, 2);
        let mut vertex_lake = vec![None; terrain.vertices.len()];
        vertex_lake[at(3, 2)] = Some(0);
        let channels = LakeChannels {
            visible: vec![1; terrain.vertices.len()],
            heights: (0..terrain.vertices.len())
                .map(|vertex| (if vertex == at(1, 2) { 6.0 } else { 4.0 }) * metres)
                .collect(),
            uv: vec![Vec2::ZERO; terrain.vertices.len()],
            owners: Vec::new(),
        };
        let lakes = Lakes {
            vertex_lake,
            lakes: vec![Lake {
                outlet,
                level,
                route: vec![outlet, at(5, 2)],
            }],
        };
        let river = River {
            nodes: [outlet, at(5, 2)]
                .map(|vertex| RiverNode {
                    vertex,
                    flow: 1,
                    surface: level,
                    position: terrain.vertices[vertex],
                })
                .into(),
            join: None,
        };
        let mut bed = vec![false; terrain.vertices.len()];
        let mut water_bed = WaterBed::new(terrain.vertices.len());
        let mut water = LakeWater::new(lakes, channels);
        let protected = terrain.perimeter_mask();
        water.finish_banks(&mut terrain, &[river], false, &protected);
        let (flowing, standing, shoreline) = water.build(&terrain, &[], &mut bed, &mut water_bed);
        assert!(bed[at(2, 2)], "the low feeder backs up to the lake");
        assert!(!bed[at(1, 2)], "the river above lake level stays flowing");
        assert!(
            !bed[at(5, 2)],
            "the lake cannot flood down its own spill channel"
        );
        assert!(
            standing
                .vertices
                .iter()
                .all(|point| point.z.to_bits() == level.to_bits())
        );
        assert!(
            flowing.vertices.iter().any(|point| {
                point.x > terrain.vertices[outlet].x && standing.vertices.contains(point)
            }),
            "the lake and outlet share a wet edge"
        );
        assert!(shoreline[outlet]);
        assert!(
            !water_bed.wet[at(3, 1)],
            "the dry corner starts the landward blend"
        );
        assert!(
            !water_bed.wet[at(3, 0)],
            "bed marking stops at incident wet faces"
        );
    }

    const COLUMN_COUNT: u32 = 5;

    fn vertex(x: u32, y: u32) -> u32 {
        y * COLUMN_COUNT + x
    }

    fn basin_fixture(spacing_metres: f32) -> (Mesh, [River; 1], Vec<bool>) {
        let heights = [
            [-1.0, 9.0, 9.0, 9.0, 9.0],
            [-1.0, 5.0, 1.0, 2.0, 9.0],
            [-1.0, 8.0, 1.0, 2.0, 9.0],
            [-1.0, 9.0, 9.0, 9.0, 9.0],
        ];
        let spacing = spacing_metres / ISLAND_WORLD_METRES;
        let mut terrain = Mesh::default();
        for (y, row) in heights.iter().enumerate() {
            for (x, height) in row.iter().enumerate() {
                terrain.vertices.push(Vec3::new(
                    x as f32 * spacing,
                    y as f32 * spacing,
                    height / ISLAND_WORLD_METRES,
                ));
            }
        }
        for y in 0..3 {
            for x in 0..COLUMN_COUNT - 1 {
                let lower_left = vertex(x, y);
                let lower_right = vertex(x + 1, y);
                let upper_left = vertex(x, y + 1);
                let upper_right = vertex(x + 1, y + 1);
                terrain.triangles.extend([
                    lower_left,
                    lower_right,
                    upper_right,
                    lower_left,
                    upper_right,
                    upper_left,
                ]);
            }
        }
        let river = River {
            nodes: [
                vertex(3, 2),
                vertex(2, 2),
                vertex(2, 1),
                vertex(1, 2),
                vertex(0, 2),
            ]
            .into_iter()
            .map(|index| RiverNode {
                vertex: index as usize,
                surface: 8.0 / ISLAND_WORLD_METRES,
                flow: 1,
                position: terrain.vertices[index as usize],
            })
            .collect(),
            join: None,
        };
        let ocean = terrain.vertices.iter().map(|point| point.z < 0.0).collect();
        (terrain, [river], ocean)
    }

    #[test]
    fn lake_uses_the_lowest_sea_escape_and_clips_a_single_flat_surface() {
        let (terrain, rivers, ocean) = basin_fixture(20.0);
        let adjacency = terrain.adjacency();
        let perimeter = terrain.perimeter_mask();
        let lakes = detect(&terrain, &adjacency, &rivers, &ocean, &[], &[], &perimeter);
        assert_eq!(lakes.lakes.len(), 1);
        let lake = &lakes.lakes[0];
        assert_eq!(lake.outlet, vertex(1, 1) as usize);
        assert_eq!(lake.level.to_bits(), (5.0 / ISLAND_WORLD_METRES).to_bits());
        assert_eq!(lake.route[0], lake.outlet);
        assert!(ocean[*lake.route.last().unwrap()]);
        assert!(
            lake.route
                .windows(2)
                .all(|pair| adjacency[pair[0]].contains(&pair[1]))
        );
        assert_eq!(lakes.vertex_lake.iter().flatten().count(), 4);
        assert!(
            lake.route
                .iter()
                .all(|&vertex| lakes.vertex_lake[vertex].is_none())
        );

        let mut water_bed = WaterBed::new(terrain.vertices.len());
        let water = lakes.build_surface(&terrain, &[], &mut water_bed);
        assert!(!water.triangles.is_empty());
        assert!(
            water
                .vertices
                .iter()
                .all(|point| point.z.to_bits() == lake.level.to_bits())
        );
        assert!(water.normals.iter().all(|&normal| normal == Vec3::Z));
        let minimum_x = water
            .vertices
            .iter()
            .map(|point| point.x)
            .fold(f32::INFINITY, f32::min);
        assert!(minimum_x >= terrain.vertices[lake.outlet].x);
        let perimeter = water.perimeter_mask();
        assert!(perimeter.iter().any(|&shore| !shore));
    }

    #[test]
    fn lake_can_fill_above_the_channel_limit() {
        let (terrain, rivers, ocean) = basin_fixture(20.0);
        let perimeter = terrain.perimeter_mask();
        let adjacency = terrain.adjacency();
        let mut excluded = vec![false; terrain.vertices.len()];
        excluded[vertex(3, 1) as usize] = true;
        let lake = detect(
            &terrain,
            &adjacency,
            &rivers,
            &ocean,
            &excluded,
            &[],
            &perimeter,
        );
        assert_eq!(lake.lakes.len(), 1);
        assert_eq!(lake.vertex_lake[vertex(3, 1) as usize], Some(0));
        assert!(
            lake.lakes[0].route.iter().all(|&vertex| !excluded[vertex]),
            "only standing water can reach the channel exclusion"
        );
    }

    #[test]
    fn lake_skips_excluded_basins_and_small_pools() {
        let (mut terrain, rivers, ocean) = basin_fixture(20.0);
        let perimeter = terrain.perimeter_mask();
        let adjacency = terrain.adjacency();
        let mut excluded = vec![false; terrain.vertices.len()];
        excluded[vertex(3, 1) as usize] = true;
        assert!(
            detect(
                &terrain, &adjacency, &rivers, &ocean, &excluded, &excluded, &perimeter
            )
            .lakes
            .is_empty()
        );

        terrain.vertices[vertex(4, 1) as usize].z = 1.0 / ISLAND_WORLD_METRES;
        assert!(
            detect(&terrain, &adjacency, &rivers, &ocean, &[], &[], &perimeter)
                .lakes
                .is_empty()
        );

        let (terrain, rivers, ocean) = basin_fixture(8.0);
        assert!(
            detect(
                &terrain,
                &terrain.adjacency(),
                &rivers,
                &ocean,
                &[],
                &[],
                &terrain.perimeter_mask(),
            )
            .lakes
            .is_empty()
        );
    }
}
