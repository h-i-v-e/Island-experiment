//! Grade the dry ground around the river contact.
use std::collections::BTreeMap;

use crate::terrain::SpatialBins;

use super::{
    ISLAND_WORLD_METRES, Mesh, RiverNetwork, ShoreConstraints, Vec2, Vec3, WaterfallPatch,
    WaterfallTerrainConstraints,
    contact_banks::{WaterLevels, dry_edges},
    geometry::RiverMeshBuffers,
    smoothstep,
};

pub(super) const FULL_RINGS: u8 = 2;
const BANK_CUT_SLOPE: f32 = 1.2;
const BANK_FULL_WIDTH_METRES: f32 = 2.0;
const BANK_BLEND_WIDTH_METRES: f32 = 8.0;
const MAX_BANK_CUT_METRES: f32 = 3.0;

/// Taper the dry side of the finished waterline across world-space distance.
/// The contact and every wet vertex stay fixed, so the water mesh can use the
/// same clipped edges and depths after the bank is softened.
pub(super) fn soften_dry_banks(
    terrain: &mut Mesh,
    network: &RiverNetwork,
    water: &WaterLevels,
    constraints: &WaterfallTerrainConstraints,
    shore: Option<&ShoreConstraints<'_>>,
) {
    let protected = |i: usize| {
        constraints.patch.get(i).copied().unwrap_or(false)
            || constraints.pinned.get(i).copied().unwrap_or(false)
            || constraints.support.get(i).copied().unwrap_or(false)
    };
    let edges = dry_edges(terrain, &water.visible, &water.heights);
    if edges.is_empty() {
        return;
    }
    let mut banks = SpatialBins::new();
    for (a, b) in edges {
        if protected(a) || protected(b) {
            continue;
        }
        let span = [a, b].map(|i| terrain.vertices[i] * ISLAND_WORLD_METRES);
        let [start, end] = span.map(Vec3::truncate);
        banks.insert(
            start.min(end) - BANK_BLEND_WIDTH_METRES,
            start.max(end) + BANK_BLEND_WIDTH_METRES,
            span,
        );
    }

    let perimeter = terrain.perimeter_mask();
    for (i, point) in terrain.vertices.iter_mut().enumerate() {
        if perimeter[i]
            || protected(i)
            || point.z <= super::SEA_PLANE_CLEARANCE
            || network.ocean.get(i).copied().unwrap_or(false)
            || (water.visible[i] != 0 && point.z <= water.heights[i])
        {
            continue;
        }
        let xy = point.truncate() * ISLAND_WORLD_METRES;
        let Some((distance_squared, contact_height)) = banks
            .nearby(xy, xy)
            .filter_map(|&span| dry_distance_to_contact(xy, span))
            .min_by(|a, b| a.0.total_cmp(&b.0))
        else {
            continue;
        };
        let distance = distance_squared.sqrt();
        let progress = (distance - BANK_FULL_WIDTH_METRES)
            / (BANK_BLEND_WIDTH_METRES - BANK_FULL_WIDTH_METRES);
        let height = point.z * ISLAND_WORLD_METRES;
        let bank_height = BANK_CUT_SLOPE.mul_add(distance, contact_height);
        let cut = (height - bank_height).clamp(0.0, MAX_BANK_CUT_METRES);
        if cut <= 0.0 {
            continue;
        }
        let target = (height - cut * (1.0 - smoothstep(progress))) / ISLAND_WORLD_METRES;
        let floor = if water.visible[i] != 0 {
            (water.heights[i] + 1.0e-8).max(super::SEA_PLANE_CLEARANCE)
        } else {
            super::SEA_PLANE_CLEARANCE
        };
        let target = shore.map_or(target, |shore| shore.height(*point, target));
        point.z = point.z.min(target.max(floor));
    }
}

fn dry_distance_to_contact(point: Vec2, [start, end]: [Vec3; 2]) -> Option<(f32, f32)> {
    let edge = end.truncate() - start.truncate();
    let offset = point - start.truncate();
    let length_squared = edge.length_squared();
    // A counterclockwise wet face leaves its dry side to the right.
    if edge.perp_dot(offset) >= 0.0 || length_squared <= f32::EPSILON {
        return None;
    }
    let fraction = (edge.dot(offset) / length_squared).clamp(0.0, 1.0);
    let distance_squared = offset.distance_squared(edge * fraction);
    (distance_squared < BANK_BLEND_WIDTH_METRES.powi(2)).then(|| {
        (
            distance_squared,
            (end.z - start.z).mul_add(fraction, start.z),
        )
    })
}

fn contour_edges(terrain: &Mesh, rungs: &[u8]) -> Vec<(usize, usize)> {
    let mut edges = BTreeMap::<_, usize>::new();
    for face in terrain.triangles.chunks_exact(3) {
        let [a, b, c] = [face[0], face[1], face[2]].map(|i| i as usize);
        for (a, b, c) in [(a, b, c), (b, c, a), (c, a, b)] {
            if rungs[a] >= 2 && rungs[a] != u8::MAX && rungs[a] == rungs[b] && rungs[c] < rungs[a] {
                *edges.entry((a.min(b), a.max(b))).or_default() += 1;
            }
        }
    }
    edges
        .into_iter()
        .filter_map(|(edge, count)| (count == 1).then_some(edge))
        .collect()
}

fn flow_direction(
    source: usize,
    terrain: &Mesh,
    network: &RiverNetwork,
    buffers: &RiverMeshBuffers,
    patches: &[WaterfallPatch],
    stations: &[f32],
    neighbours: &[usize],
) -> Vec2 {
    let owner = buffers.owners[source].expect("apron source is an owned bank");
    let point = terrain.vertices[source].truncate();
    if let Some(patch) = patches
        .iter()
        .filter(|patch| {
            let (along, lateral) = patch.local_coordinates(point);
            patch.owns_local_channel(owner)
                && along >= -WaterfallPatch::face_run() - super::WATERFALL_EDGE_BLEND_RUN
                && along <= patch.downstream_extent()
                && lateral.abs() <= patch.half_width * 2.5
        })
        .min_by(|a, b| {
            a.local_coordinates(point)
                .1
                .abs()
                .total_cmp(&b.local_coordinates(point).1.abs())
        })
    {
        return patch.direction;
    }
    if let Some(river) = network.rivers.get(owner.river as usize)
        && river.nodes.get(owner.node as usize).is_some()
    {
        return super::channel::river_node_flow_direction(
            terrain,
            &river.nodes,
            owner.node as usize,
        );
    }
    // Refined contacts can outlive an authored node. Recover the local flow
    // axis from the frozen station field rather than animation side signs.
    neighbours
        .iter()
        .filter(|&&i| buffers.owners[i].is_some_and(|other| other.river == owner.river))
        .map(|&i| {
            let edge = terrain.vertices[i].truncate() - point;
            edge * ((stations[i] - stations[source]) / edge.length_squared().max(1.0e-16))
        })
        .sum::<Vec2>()
        .normalize_or_zero()
}

pub(super) fn constraints(
    terrain: &Mesh,
    network: &RiverNetwork,
    buffers: &RiverMeshBuffers,
    patches: &[WaterfallPatch],
    stations: &[f32],
    outlets: &[usize],
) -> Vec<(usize, usize)> {
    let adjacency = terrain.adjacency();
    let perimeter = terrain.perimeter_mask();
    let mut rungs = vec![u8::MAX; terrain.vertices.len()];
    let mut sources = vec![usize::MAX; terrain.vertices.len()];
    let mut frontier = Vec::new();
    for (i, &coverage) in buffers.coverage.iter().enumerate() {
        if super::is_river_boundary(coverage)
            && buffers.owners[i].is_some()
            && buffers.surfaces[i] > 0.0
            && terrain.vertices[i].z > 0.0
            && !perimeter[i]
        {
            rungs[i] = 1;
            sources[i] = i;
            frontier.push(i);
        }
    }
    let mut start = 0;
    for ring in 1..=FULL_RINGS {
        let end = frontier.len();
        for index in start..end {
            let i = frontier[index];
            let source = sources[i];
            let width = buffers.target_half_widths[source];
            for &next in &adjacency[i] {
                if buffers.coverage[next] != 0
                    || perimeter[next]
                    || terrain.vertices[next].z <= 0.0
                    || network.ocean.get(next).copied().unwrap_or(false)
                    || rungs[next] < ring + 1
                    || terrain.vertices[next]
                        .truncate()
                        .distance(terrain.vertices[source].truncate())
                        > width * 1.5
                {
                    continue;
                }
                if rungs[next] == u8::MAX {
                    frontier.push(next);
                } else {
                    let old = sources[next];
                    let distance = |s: usize| {
                        terrain.vertices[next]
                            .truncate()
                            .distance_squared(terrain.vertices[s].truncate())
                    };
                    if distance(old) <= distance(source) {
                        continue;
                    }
                }
                rungs[next] = ring + 1;
                sources[next] = source;
            }
        }
        start = end;
    }
    contour_edges(terrain, &rungs)
        .into_iter()
        .filter_map(|(a, b)| {
            let source_a = sources[a];
            let source_b = sources[b];
            let first = buffers.owners[source_a]?;
            let second = buffers.owners[source_b]?;
            if outlets.get(first.river as usize) != outlets.get(second.river as usize) {
                return None;
            }
            let station = |i: usize, source: usize| {
                stations[source]
                    + (terrain.vertices[i].truncate() - terrain.vertices[source].truncate()).dot(
                        flow_direction(
                            source,
                            terrain,
                            network,
                            buffers,
                            patches,
                            stations,
                            &adjacency[source],
                        ),
                    )
            };
            let delta = station(a, source_a) - station(b, source_b);
            if delta > 1.0e-8 {
                Some((a, b))
            } else if delta < -1.0e-8 {
                Some((b, a))
            } else {
                None
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rivers::{lakes::Lakes, surface};

    #[test]
    fn dry_bank_taper_keeps_water_contacts_perimeter_and_waterfall_support() {
        let mut terrain = Mesh::default();
        let columns = 5;
        for row in 0..4 {
            for (x, height) in [
                (-2.0, 8.0),
                (0.0, 10.0),
                (1.0, 14.0),
                (5.0, 18.0),
                (12.0, 20.0),
            ] {
                terrain
                    .vertices
                    .push(Vec3::new(100.0 + x, 100.0 + row as f32, height) / ISLAND_WORLD_METRES);
            }
            if row == 0 {
                continue;
            }
            for col in 0..columns - 1 {
                let a = (row - 1) * columns + col;
                let b = a + columns;
                terrain.triangles.extend([a, a + 1, b, b, a + 1, b + 1]);
            }
        }

        let count = terrain.vertices.len();
        let water = WaterLevels {
            visible: vec![2; count],
            heights: vec![10.0 / ISLAND_WORLD_METRES; count],
        };
        let network = RiverNetwork {
            rivers: Vec::new(),
            join_vertices: Vec::new(),
            waterfalls: Vec::new(),
            river_mesh_ends: Vec::new(),
            max_flow: 0,
            max_height: 20.0 / ISLAND_WORLD_METRES,
            ocean: vec![false; count],
            perimeter: terrain.perimeter_mask(),
            cross_sections: Vec::new(),
            lakes: Lakes::default(),
        };
        let mut constraints = WaterfallTerrainConstraints {
            patch: vec![false; count],
            pinned: vec![false; count],
            support: vec![false; count],
            water_unclamped: vec![false; count],
            terrain_ceiling: vec![f32::INFINITY; count],
        };
        constraints.support[12] = true;

        let uv = vec![Vec2::ZERO; count];
        let before_water =
            surface::build_with_heights(&terrain, &water.visible, &water.heights, &uv);
        let before = terrain.vertices.clone();
        soften_dry_banks(&mut terrain, &network, &water, &constraints, None);
        let after_water =
            surface::build_with_heights(&terrain, &water.visible, &water.heights, &uv);

        let height = |index: usize| terrain.vertices[index].z * ISLAND_WORLD_METRES;
        assert!((height(7) - 11.2).abs() < 1.0e-4);
        assert!((height(8) - 17.0).abs() < 1.0e-4);
        for i in [2, 5, 6, 9, 12] {
            assert_eq!(terrain.vertices[i], before[i]);
        }
        assert_eq!(before_water.vertices, after_water.vertices);
        assert_eq!(before_water.triangles, after_water.triangles);
    }
}
