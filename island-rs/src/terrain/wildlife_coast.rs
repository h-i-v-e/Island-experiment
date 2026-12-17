//! Wildlife queries use the unsliced, graded LOD0 waterline. The index belongs
//! to Terrain so replacing or rolling back a road grade also swaps its coast.
use super::{
    ISLAND_WORLD_METRES, Island, Mesh, Terrain, TriangleIndex, Vec2, Vec3, precise_height,
};
use std::sync::OnceLock;

#[derive(Debug, Default)]
pub(super) struct CoastCache(OnceLock<CoastIndex>);

// Derived from the resident mesh, never serialized or copied between residents.
impl Clone for CoastCache {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl PartialEq for CoastCache {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

pub(crate) struct CoastSample {
    pub(crate) is_sea: bool,
    pub(crate) nearest: Option<(Vec2, Vec2)>,
}

#[derive(Debug)]
struct CoastIndex {
    ocean: Ocean,
    freshwater: Option<TriangleIndex>,
    segments: Vec<Segment>,
    // Sorted (cell, segment) pairs keep empty sections and sparse shores cheap.
    cells: Vec<(u32, u32)>,
}

#[derive(Debug)]
struct Segment {
    start: Vec2,
    end: Vec2,
    inland: Vec2,
}

impl Island {
    pub(crate) fn prepare_wildlife_coast(&self) {
        self.terrain
            .wildlife_coast
            .0
            .get_or_init(|| CoastIndex::build(self));
    }

    /// Never waits for a worker. Off-section searches contribute a nearest
    /// segment across a seam, but only the owning section classifies the point.
    pub(crate) fn wildlife_coast(&self, point: Vec3, radius_metres: f32) -> Option<CoastSample> {
        let index = self.terrain.wildlife_coast.0.get()?;
        if !point.is_finite() || !radius_metres.is_finite() || radius_metres < 0.0 {
            return None;
        }
        let point = point.truncate();
        let on_section = point.min_element() >= 0.0 && point.max_element() <= 1.0;
        let is_sea = on_section && index.is_sea(&self.terrain, &self.river_mesh, point)?;
        let nearest = index.nearest(point, radius_metres / ISLAND_WORLD_METRES);
        Some(CoastSample { is_sea, nearest })
    }
}

// One bit per vertex after construction. Use a temporary disjoint set over
// submerged mesh edges instead of rebuilding the full terrain adjacency and
// perimeter tables. A dry vertex cannot connect two submerged components.
#[derive(Debug)]
struct Ocean(Vec<u64>);

impl Ocean {
    fn build(mesh: &Mesh, strip: bool) -> Self {
        let sea = mesh.vertices.len() as u32;
        let mut parents: Vec<_> = mesh
            .vertices
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let open = p.y <= 0.0 || (!strip && (p.x <= 0.0 || p.x >= 1.0 || p.y >= 1.0));
                if open && p.z < 0.0 { sea } else { i as u32 }
            })
            .chain([sea])
            .collect();
        for face in mesh.triangles.chunks_exact(3) {
            let mut wet = face
                .iter()
                .copied()
                .filter(|&i| mesh.vertices[i as usize].z < 0.0);
            if let Some(first) = wet.next() {
                for next in wet {
                    let a = root(&mut parents, first);
                    let b = root(&mut parents, next);
                    parents[a.min(b) as usize] = a.max(b);
                }
            }
        }
        let mut bits = vec![0; mesh.vertices.len().div_ceil(64)];
        for i in 0..sea {
            if root(&mut parents, i) == sea {
                bits[i as usize / 64] |= 1 << (i % 64);
            }
        }
        Self(bits)
    }

    fn contains(&self, vertex: u32) -> bool {
        self.0[vertex as usize / 64] & (1 << (vertex % 64)) != 0
    }
}

fn root(parents: &mut [u32], mut i: u32) -> u32 {
    while parents[i as usize] != i {
        let grandparent = parents[parents[i as usize] as usize];
        parents[i as usize] = grandparent;
        i = grandparent;
    }
    i
}

const GRID: u32 = 96;

fn cell(point: Vec2) -> [u32; 2] {
    (point * GRID as f32)
        .clamp(Vec2::ZERO, Vec2::splat((GRID - 1) as f32))
        .as_uvec2()
        .to_array()
}

impl CoastIndex {
    fn build(island: &Island) -> Self {
        let mesh = island.terrain.mesh();
        let water = &island.river_mesh;
        let mut index = Self {
            ocean: Ocean::build(mesh, island.coastal_strip.is_some()),
            freshwater: (!water.triangles.is_empty()).then(|| TriangleIndex::new(water)),
            segments: Vec::new(),
            cells: Vec::new(),
        };
        let mut covered = Vec::new();
        for face in mesh.triangles.chunks_exact(3) {
            if !face.iter().any(|&i| index.ocean.contains(i)) {
                continue;
            }
            let vertices = [0, 1, 2].map(|i| mesh.vertices[face[i] as usize]);
            if let Some(segment) = waterline(vertices) {
                index.add_exposed(water, &segment, &mut covered);
            }
        }
        index.cells.sort_unstable();
        index.segments.shrink_to_fit();
        index.cells.shrink_to_fit();
        index
    }

    // A riverbed near its mouth can be below sea level while the actual
    // surface is freshwater. Subtract the projected water triangles once.
    fn add_exposed(&mut self, water: &Mesh, segment: &Segment, covered: &mut Vec<(f32, f32)>) {
        let a = segment.start;
        let b = segment.end;
        covered.clear();
        if let Some(index) = &self.freshwater {
            for face in index.faces_in_bounds(a.min(b), a.max(b)) {
                let vertices = face_vertices(water, face).map(Vec3::truncate);
                if let Some(interval) = overlap(a, b, vertices) {
                    covered.push(interval);
                }
            }
        }
        covered.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let mut cursor: f32 = 0.0;
        for &(start, end) in covered.iter() {
            if start > cursor {
                self.insert(a.lerp(b, cursor), a.lerp(b, start), segment.inland);
            }
            cursor = cursor.max(end);
        }
        if cursor < 1.0 {
            self.insert(a.lerp(b, cursor), b, segment.inland);
        }
    }

    fn insert(&mut self, start: Vec2, end: Vec2, inland: Vec2) {
        if start == end {
            return;
        }
        let id = self.segments.len() as u32;
        self.segments.push(Segment { start, end, inland });
        let [x0, y0] = cell(start.min(end));
        let [x1, y1] = cell(start.max(end));
        for y in y0..=y1 {
            for x in x0..=x1 {
                self.cells.push((y * GRID + x, id));
            }
        }
    }

    fn is_sea(&self, terrain: &Terrain, water: &Mesh, point: Vec2) -> Option<bool> {
        let mesh = terrain.mesh();
        let submerged = terrain
            .triangle_index
            .candidates(point)
            .iter()
            .find_map(|&face| {
                let height = precise_height(point, face_vertices(mesh, face))?;
                let offset = face as usize * 3;
                Some(
                    height < 0.0
                        && mesh.triangles[offset..offset + 3]
                            .iter()
                            .any(|&i| self.ocean.contains(i)),
                )
            })?;
        Some(
            submerged
                && !self.freshwater.as_ref().is_some_and(|index| {
                    index.candidates(point).iter().any(|&face| {
                        precise_height(point, face_vertices(water, face)).is_some_and(|z| z > 0.0)
                    })
                }),
        )
    }

    fn nearest(&self, point: Vec2, radius: f32) -> Option<(Vec2, Vec2)> {
        let [x0, y0] = cell(point - radius);
        let [x1, y1] = cell(point + radius);
        let mut best = None;
        let mut limit = radius * radius;
        for y in y0..=y1 {
            let first = self.cells.partition_point(|&(key, _)| key < y * GRID + x0);
            for &(key, id) in &self.cells[first..] {
                if key > y * GRID + x1 {
                    break;
                }
                let segment = &self.segments[id as usize];
                let axis = segment.end - segment.start;
                let t = (point - segment.start).dot(axis) / axis.length_squared();
                let nearest = segment.start + axis * t.clamp(0., 1.);
                let distance = point.distance_squared(nearest);
                if distance <= limit {
                    limit = distance;
                    best = Some((nearest, segment.inland));
                }
            }
        }
        best
    }
}

fn face_vertices(mesh: &Mesh, face: u32) -> [Vec3; 3] {
    [0, 1, 2].map(|i| mesh.vertices[mesh.triangles[face as usize * 3 + i] as usize])
}

// The two crossings share either the lone wet vertex or the lone dry one.
// Interpolate wet-to-dry consistently so adjacent triangles share endpoints.
fn waterline([a, b, c]: [Vec3; 3]) -> Option<Segment> {
    let wet = |v: Vec3| v.z < 0.0;
    let (pivot, first, second) = match (wet(a), wet(b), wet(c)) {
        (first_wet, next_wet, last_wet) if first_wet == next_wet && next_wet == last_wet => {
            return None;
        }
        (first_wet, next_wet, _) if first_wet == next_wet => (c, a, b),
        (_, next_wet, last_wet) if next_wet == last_wet => (a, b, c),
        _ => (b, c, a),
    };
    let crossing = |other: Vec3| {
        let (low, high) = if wet(pivot) {
            (pivot, other)
        } else {
            (other, pivot)
        };
        low.truncate()
            .lerp(high.truncate(), low.z / (low.z - high.z))
    };
    let start = crossing(first);
    let end = crossing(second);
    let normal = (end - start).perp().try_normalize()?;
    let toward_land = if wet(pivot) {
        start - pivot.truncate()
    } else {
        pivot.truncate() - start
    };
    let inland = normal * normal.dot(toward_land).signum();
    Some(Segment { start, end, inland })
}

// Intersect the segment parameter with the three inward half-planes.
fn overlap(origin: Vec2, target: Vec2, [p, q, r]: [Vec2; 3]) -> Option<(f32, f32)> {
    let orientation = (q - p).perp_dot(r - p);
    if orientation == 0.0 {
        return None;
    }
    let (mut start, mut end) = (0.0_f32, 1.0_f32);
    for (from, to) in [(p, q), (q, r), (r, p)] {
        let normal = (to - from).perp() * orientation.signum();
        let left = normal.dot(origin - from);
        let right = normal.dot(target - from);
        if left < 0.0 && right < 0.0 {
            return None;
        }
        if left < 0.0 {
            start = start.max(left / (left - right));
        } else if right < 0.0 {
            end = end.min(left / (left - right));
        }
    }
    (start < end).then_some((start, end))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CoastalStripOptions, ForestOptions};

    fn shore() -> Island {
        let mut island = Island::shared_forest_fixture(ForestOptions::default());
        island.terrain = Terrain::new(Mesh {
            vertices: vec![
                Vec3::new(0., 0., -0.01),
                Vec3::new(1., 0., -0.01),
                Vec3::new(1., 1., 0.01),
                Vec3::new(0., 1., 0.01),
            ],
            triangles: vec![0, 1, 2, 0, 2, 3],
            ..Mesh::default()
        });
        island
    }

    #[test]
    fn projects_onto_the_same_waterline_from_either_side_and_across_a_seam() {
        let island = shore();
        island.prepare_wildlife_coast();
        let index = island.terrain.wildlife_coast.0.get().unwrap();
        island.prepare_wildlife_coast();
        assert!(std::ptr::eq(
            index,
            island.terrain.wildlife_coast.0.get().unwrap()
        ));
        for (x, y, sea) in [(0.13, 0.49, true), (0.87, 0.51, false), (0.25, 0.5, false)] {
            let point = Vec3::new(x, y, 7.);
            let sample = island.wildlife_coast(point, 21.).unwrap();
            assert_eq!(sample.is_sea, sea);
            let (nearest, direction) = sample.nearest.unwrap();
            assert!(nearest.distance(Vec2::new(x, 0.5)) < 1e-6);
            assert_eq!(direction, Vec2::Y);
        }
        let far = island
            .wildlife_coast(Vec3::new(0.1, 0.49, 0.), 19.)
            .unwrap();
        assert!(far.is_sea && far.nearest.is_none());
        let seam = island
            .wildlife_coast(Vec3::new(-0.001, 0.5, 0.), 3.)
            .unwrap();
        assert_eq!(seam.nearest, Some((Vec2::new(0., 0.5), Vec2::Y)));
        assert!(
            island
                .wildlife_coast(Vec3::new(0.25, 0.5, 0.), 0.)
                .unwrap()
                .nearest
                .is_some()
        );
    }

    #[test]
    fn below_sea_ponds_and_strip_side_depressions_are_not_ocean() {
        let mut island = shore();
        island.coastal_strip = Some(CoastalStripOptions::default());
        // Both depressions are separated from the seaward edge by dry vertices.
        let mesh = &mut island.terrain.mesh;
        mesh.vertices.extend([
            Vec3::new(0.45, 0.7, 0.01),
            Vec3::new(0.55, 0.7, 0.01),
            Vec3::new(0.5, 0.8, -0.01),
            Vec3::new(0.0, 0.8, -0.01),
            Vec3::new(0.0, 0.7, 0.01),
        ]);
        mesh.triangles = vec![
            0, 1, 4, 1, 5, 4, 1, 2, 5, 4, 5, 6, 5, 2, 6, 2, 3, 6, 3, 4, 6, 3, 7, 4, 7, 8, 4, 8, 0,
            4,
        ];
        island.terrain.triangle_index = TriangleIndex::new(mesh);
        island.prepare_wildlife_coast();
        for x in [0.0, 0.5] {
            let sample = island.wildlife_coast(Vec3::new(x, 0.8, 0.), 150.).unwrap();
            assert!(!sample.is_sea && sample.nearest.is_none());
        }
        let sea = island
            .wildlife_coast(Vec3::new(0.5, 0.01, 0.), 10.)
            .unwrap();
        assert!(sea.is_sea);
    }

    #[test]
    fn freshwater_cover_masks_both_submerged_riverbeds_and_their_banks() {
        let mut island = shore();
        island.river_mesh = Mesh {
            vertices: vec![
                Vec3::new(0.4, 0.45, 0.),
                Vec3::new(0.6, 0.45, 0.),
                Vec3::new(0.6, 0.6, 0.01),
                Vec3::new(0.4, 0.6, 0.01),
            ],
            triangles: vec![0, 1, 2, 0, 2, 3],
            ..Mesh::default()
        };
        island.prepare_wildlife_coast();
        let sample = island
            .wildlife_coast(Vec3::new(0.5, 0.49, 0.), 150.)
            .unwrap();
        assert!(!sample.is_sea && sample.nearest.is_none());
        let near = island
            .wildlife_coast(Vec3::new(0.41, 0.49, 0.), 35.)
            .unwrap();
        assert!(near.nearest.unwrap().0.distance(Vec2::new(0.4, 0.5)) < 1e-6);
        let sea = island
            .wildlife_coast(Vec3::new(0.5, 0.4, 0.), 100.)
            .unwrap();
        assert!(sea.is_sea);
    }

    #[test]
    fn newly_graded_or_cloned_terrain_needs_preparation_and_invalid_inputs_miss() {
        let mut island = shore();
        island.prepare_wildlife_coast();
        assert!(island.wildlife_coast(Vec3::NAN, 10.).is_none());
        assert!(island.wildlife_coast(Vec3::ZERO, -1.).is_none());
        assert!(island.wildlife_coast(Vec3::ZERO, f32::INFINITY).is_none());
        let original = std::mem::replace(&mut island.terrain, shore().terrain);
        assert!(island.wildlife_coast(Vec3::ZERO, 1.).is_none());
        island.terrain = original.clone();
        assert!(island.wildlife_coast(Vec3::ZERO, 1.).is_none());
        island.terrain = original;
        assert!(island.wildlife_coast(Vec3::ZERO, 1.).unwrap().is_sea);
    }
}
