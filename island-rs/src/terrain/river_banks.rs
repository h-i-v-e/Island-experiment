//! Optional, derived river access data. Index the unsliced water mesh so that
//! clipping a render tile can never create a false bank across the channel.
use super::{ISLAND_WORLD_METRES, Island, Mesh, Terrain, Vec2, Vec3};
use std::sync::OnceLock;

const SETBACK: f32 = 0.75 / ISLAND_WORLD_METRES;
const MIN_WATER_HEIGHT: f32 = 0.30 / ISLAND_WORLD_METRES;
const MAX_BANK_RISE: f32 = 1.5 / ISLAND_WORLD_METRES;
const MIN_UP: f32 = 0.8;
// Allow for rounding when a bank runs almost parallel to a face boundary.
const FACE_INSET: f32 = 0.0005 / ISLAND_WORLD_METRES;

#[derive(Debug, Default)]
pub(super) struct RiverBankCache(OnceLock<BankIndex>);

// Derived data is neither snapshot state nor part of island identity.
impl Clone for RiverBankCache {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl PartialEq for RiverBankCache {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[derive(Debug)]
struct BankIndex {
    divisions: u32,
    spans: Vec<BankSpan>,
}

#[derive(Debug, PartialEq)]
struct BankSpan {
    tile: u32,
    start: Vec3,
    end: Vec3,
}

impl Island {
    /// Call on a worker after final grading. The first preparation fixes the
    /// resident island's LOD0 grid. Repeating it with the same grid is free.
    #[must_use]
    pub fn prepare_river_banks(&self, divisions: u32) -> bool {
        if !(1..=256).contains(&divisions) {
            return false;
        }
        let index = self
            .river_banks
            .0
            .get_or_init(|| BankIndex::build(&self.river_mesh, &self.terrain, divisions));
        index.divisions == divisions
    }

    /// Nearest supported landing in one row-major LOD0 tile, in normalized
    /// native XY / Z-up coordinates. Never builds or waits for a pending index.
    #[must_use]
    pub fn nearest_river_bank(&self, divisions: u32, tile: u32, origin: Vec3) -> Option<Vec3> {
        let index = self.river_banks.0.get()?;
        if divisions != index.divisions || tile >= divisions * divisions || !origin.is_finite() {
            return None;
        }
        let mut best = None;
        let mut distance = f32::INFINITY;
        let first = index.spans.partition_point(|span| span.tile < tile);
        for span in index.spans[first..]
            .iter()
            .take_while(|span| span.tile == tile)
        {
            let axis = (span.end - span.start).truncate();
            let t = (origin - span.start).truncate().dot(axis) / axis.length_squared();
            let projected = span.start + (span.end - span.start) * t.clamp(0.0, 1.0);
            let d = projected.truncate().distance_squared(origin.truncate());
            if d < distance && !self.caves.removes_terrain_surface(projected) {
                distance = d;
                best = Some(projected);
            }
        }
        best
    }
}

impl BankIndex {
    fn build(mesh: &Mesh, terrain: &Terrain, divisions: u32) -> Self {
        let mut index = Self {
            divisions,
            spans: Vec::new(),
        };
        if mesh.uv.len() != mesh.vertices.len() {
            return index;
        }
        // U is zero at a river bank, positive inside, negative for lake water.
        // Count only potential bank edges. An internal diagonal may also join
        // two zero-U vertices, but occurs in more than one triangle.
        let mut edges = Vec::new();
        for triangle in mesh.triangles.chunks_exact(3) {
            let [a, b, c] = [triangle[0], triangle[1], triangle[2]];
            for (i, j, opposite) in [(a, b, c), (b, c, a), (c, a, b)] {
                if mesh.uv[i as usize].x == 0.0 && mesh.uv[j as usize].x == 0.0 {
                    edges.push((i.min(j), i.max(j), opposite));
                }
            }
        }
        edges.sort_unstable();
        for group in edges.chunk_by(|a, b| a.0 == b.0 && a.1 == b.1) {
            if let &[(a, b, c)] = group {
                let [start, end, inside] = [a, b, c].map(|i| mesh.vertices[i as usize]);
                index.add_edge(terrain, start, end, inside);
            }
        }
        // The same face can occur in more than one spatial bin.
        index.spans.sort_unstable_by_key(|span| {
            (
                span.tile,
                span.start.to_array().map(f32::to_bits),
                span.end.to_array().map(f32::to_bits),
            )
        });
        index.spans.dedup();
        index.spans.shrink_to_fit();
        index
    }

    fn add_edge(&mut self, terrain: &Terrain, start: Vec3, end: Vec3, inside: Vec3) {
        let axis = end - start;
        let side = axis.truncate().perp_dot((inside - start).truncate());
        if side == 0.0
            || axis.z.abs() > axis.truncate().length()
            || start.z.max(end.z) < MIN_WATER_HEIGHT
        {
            return;
        }
        // Banks are buried into the terrain. Step away from the wet triangle
        // before assigning a tile, even if that puts the landing next door.
        let offset = axis.truncate().perp().normalize() * (-side.signum() * SETBACK);
        let dry_start = start + offset.extend(0.0);
        let dry_end = end + offset.extend(0.0);
        if !dry_start.is_finite() || !dry_end.is_finite() {
            return;
        }
        let lo = dry_start.min(dry_end).truncate();
        let hi = dry_start.max(dry_end).truncate();
        let mesh = &terrain.mesh;
        for face in terrain.triangle_index.faces_in_bounds(lo, hi) {
            let [p, q, r] =
                [0, 1, 2].map(|i| mesh.vertices[mesh.triangles[face as usize * 3 + i] as usize]);
            let min = p.min(q).min(r).truncate();
            let max = p.max(q).max(r).truncate();
            if min.cmpgt(hi).any() || max.cmplt(lo).any() {
                continue;
            }
            if let Some((start, end)) = supported_span(dry_start, dry_end, [p, q, r]) {
                self.add_span(start, end);
            }
        }
    }

    #[allow(clippy::cast_precision_loss)] // Grid dimensions never exceed 256.
    fn add_span(&mut self, a: Vec3, b: Vec3) {
        let grid = self.divisions as f32;
        let cell = |p: Vec3| {
            (p.truncate() * grid)
                .clamp(Vec2::ZERO, Vec2::splat(grid - 1.0))
                .as_uvec2()
        };
        let lo = cell(a.min(b));
        let hi = cell(a.max(b));
        for y in lo.y..=hi.y {
            for x in lo.x..=hi.x {
                let lower = Vec2::new(x as f32, y as f32) / grid;
                if let Some((start, end)) = clip(a, b, lower, lower + 1.0 / grid) {
                    self.spans.push(BankSpan {
                        tile: y * self.divisions + x,
                        start,
                        end,
                    });
                }
            }
        }
    }
}

// Along a straight bank edge both the terrain plane and water height
// vary linearly. Clip once on the worker, including partial dry sections,
// so the player query needs only a projection onto each surviving span.
fn supported_span(start: Vec3, end: Vec3, [p, q, r]: [Vec3; 3]) -> Option<(Vec3, Vec3)> {
    let normal = (q - p).cross(r - p);
    if normal.z == 0.0 || normal.z.abs() < MIN_UP * normal.length() {
        return None;
    }
    let mut range = Interval::full();
    for (u, v) in [(p, q), (q, r), (r, p)] {
        let inward = (v - u).truncate().perp() * normal.z.signum();
        let inset = FACE_INSET * inward.length();
        range.retain_positive(
            inward.dot((start - u).truncate()) - inset,
            inward.dot((end - u).truncate()) - inset,
        )?;
    }
    let rise = |v: Vec3| normal.dot(p - v) / normal.z;
    let (start_rise, end_rise) = (rise(start), rise(end));
    range.retain_positive(start.z - MIN_WATER_HEIGHT, end.z - MIN_WATER_HEIGHT)?;
    range.retain_positive(start_rise, end_rise)?;
    range.retain_positive(MAX_BANK_RISE - start_rise, MAX_BANK_RISE - end_rise)?;
    let at = |t: f32| {
        let point = start + (end - start) * t;
        point + Vec3::Z * rise(point)
    };
    Some((at(range.start), at(range.end)))
}

// Keep the upper edge exclusive. A point on a seam belongs to exactly one
// tile and must retire with that tile.
fn clip(a: Vec3, b: Vec3, lower: Vec2, upper: Vec2) -> Option<(Vec3, Vec3)> {
    let upper = upper - f32::EPSILON;
    let mut range = Interval::full();
    for i in 0..2 {
        range.retain_positive(a[i] - lower[i], b[i] - lower[i])?;
        range.retain_positive(upper[i] - a[i], upper[i] - b[i])?;
    }
    let at = |t: f32| {
        let p = a + (b - a) * t;
        p.truncate().clamp(lower, upper).extend(p.z)
    };
    let start = at(range.start);
    let end = at(range.end);
    (start.truncate() != end.truncate()).then_some((start, end))
}

struct Interval {
    start: f32,
    end: f32,
}

impl Interval {
    fn full() -> Self {
        Self {
            start: 0.0,
            end: 1.0,
        }
    }

    // Intersect with the portion where lerp(a, b, t) >= 0.
    fn retain_positive(&mut self, a: f32, b: f32) -> Option<()> {
        if a < 0.0 && b < 0.0 {
            return None;
        }
        if a < 0.0 {
            self.start = self.start.max(a / (a - b));
        } else if b < 0.0 {
            self.end = self.end.min(a / (a - b));
        }
        (self.start < self.end).then_some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ForestOptions;

    // The fixture's flat ground is at z=0.02. Flow runs along X, with the
    // wet side to the north. Only the first two vertices have bank UVs.
    fn bank() -> Island {
        let mut island = Island::shared_forest_fixture(ForestOptions::default());
        island.river_mesh = Mesh {
            vertices: vec![
                Vec3::new(0.323, 0.34, 0.0198),
                Vec3::new(0.358, 0.34, 0.0198),
                Vec3::new(0.34, 0.349, 0.0198),
            ],
            triangles: vec![0, 1, 2],
            uv: vec![Vec2::ZERO, Vec2::ZERO, Vec2::X],
            ..Mesh::default()
        };
        island
    }

    const TILE: u32 = 21 * 64 + 21;
    const PLAYER: Vec3 = Vec3::new(0.339, 0.337, 0.5);

    #[test]
    fn prepared_query_projects_onto_the_dry_side_and_uses_actual_ground_height() {
        let island = bank();
        assert_eq!(island.nearest_river_bank(64, TILE, PLAYER), None);
        assert!(!island.prepare_river_banks(0));
        assert!(!island.prepare_river_banks(257));
        assert!(island.prepare_river_banks(64));
        assert!(island.prepare_river_banks(64));
        assert!(!island.prepare_river_banks(16));
        assert_eq!(island.nearest_river_bank(16, 1, PLAYER), None);
        assert_eq!(island.nearest_river_bank(64, 4096, PLAYER), None);
        assert_eq!(island.nearest_river_bank(64, TILE, Vec3::NAN), None);
        assert_eq!(island.nearest_river_bank(64, TILE - 64, PLAYER), None);

        let hit = island.nearest_river_bank(64, TILE, PLAYER).unwrap();
        assert!(hit.abs_diff_eq(Vec3::new(PLAYER.x, 0.34 - SETBACK, 0.02), 1e-7));
        let mut reversed = bank();
        reversed.river_mesh.triangles.reverse();
        assert!(reversed.prepare_river_banks(64));
        assert_eq!(reversed.nearest_river_bank(64, TILE, PLAYER), Some(hit));
    }

    #[test]
    fn clipped_endpoints_stay_inside_their_tiles_when_the_player_is_elsewhere() {
        let island = bank();
        assert!(island.prepare_river_banks(64));
        for x in 20_u16..=22 {
            for player in [Vec3::ZERO, Vec3::ONE] {
                let hit = island
                    .nearest_river_bank(64, 21 * 64 + u32::from(x), player)
                    .unwrap();
                assert!((f32::from(x)..f32::from(x + 1)).contains(&(hit.x * 64.0)));
            }
        }
        assert_eq!(island.nearest_river_bank(64, TILE + 2, PLAYER), None);
    }

    #[test]
    fn setback_can_move_the_owner_into_the_neighbouring_tile() {
        let mut island = bank();
        for v in &mut island.river_mesh.vertices[..2] {
            v.y = 22.0 / 64.0 + SETBACK * 0.5;
        }
        assert!(island.prepare_river_banks(64));
        assert!(island.nearest_river_bank(64, TILE, PLAYER).is_some());
        assert!(island.nearest_river_bank(64, TILE + 64, PLAYER).is_none());
    }

    #[test]
    fn internal_edges_lakes_and_sea_are_never_banks() {
        let island = bank();
        let mut mesh = island.river_mesh;
        mesh.vertices.push(Vec3::new(0.34, 0.331, 0.0198));
        mesh.uv.push(Vec2::X);
        mesh.triangles.extend([1, 0, 3]);
        assert!(
            BankIndex::build(&mesh, &island.terrain, 64)
                .spans
                .is_empty()
        );
        mesh.triangles.truncate(3);
        mesh.uv.fill(-Vec2::X);
        assert!(
            BankIndex::build(&mesh, &island.terrain, 64)
                .spans
                .is_empty()
        );
        mesh.uv.fill(Vec2::ZERO);
        for v in &mut mesh.vertices {
            v.z = 0.0;
        }
        assert!(
            BankIndex::build(&mesh, &island.terrain, 64)
                .spans
                .is_empty()
        );
    }

    #[test]
    fn clips_partial_dry_ground_and_rejects_cliffs() {
        let a = Vec3::new(0.32, 0.33, 0.0205);
        let b = Vec3::new(0.35, 0.33, 0.0195);
        let mut triangle = [
            Vec3::new(0.31, 0.32, 0.02),
            Vec3::new(0.37, 0.32, 0.02),
            Vec3::new(0.31, 0.38, 0.02),
        ];
        let (start, end) = supported_span(a, b, triangle).unwrap();
        assert!(start.abs_diff_eq(Vec3::new(0.335, 0.33, 0.02), 1e-6));
        assert!(end.abs_diff_eq(Vec3::new(0.35, 0.33, 0.02), 1e-6));
        triangle[2].z += 0.10;
        assert!(supported_span(a, b, triangle).is_none());
    }

    #[test]
    fn grazing_spans_keep_a_perpendicular_margin_inside_the_supporting_face() {
        let triangle = [
            Vec3::new(0.31, 0.32, 0.02),
            Vec3::new(0.37, 0.32, 0.02),
            Vec3::new(0.31, 0.38, 0.02),
        ];
        let a = Vec3::new(0.32, 0.31999, 0.0198);
        let b = Vec3::new(0.35, 0.32001, 0.0198);
        let (start, _) = supported_span(a, b, triangle).unwrap();
        assert!(start.y - triangle[0].y > FACE_INSET * 0.9);
    }

    #[test]
    fn skip_submerged_or_inaccessible_banks_and_find_the_next_usable_one() {
        let mut island = bank();
        for height in [0.021, 0.015] {
            for v in &mut island.river_mesh.vertices[..2] {
                v.z = height;
            }
            assert!(
                BankIndex::build(&island.river_mesh, &island.terrain, 64)
                    .spans
                    .is_empty()
            );
        }
        let mesh = &mut island.river_mesh;
        let other = bank().river_mesh;
        mesh.vertices
            .extend(other.vertices.into_iter().map(|v| v + Vec3::Y * 0.003));
        mesh.uv.extend(other.uv);
        mesh.triangles.extend([3, 4, 5]);
        assert!(island.prepare_river_banks(64));
        let hit = island.nearest_river_bank(64, TILE, PLAYER).unwrap();
        assert!((hit.y - (0.343 - SETBACK)).abs() < 1e-7);
    }
}
