//! A periodic alongshore height field shared by the desert grid and coastal terrain.

use glam::DVec3;

use crate::{ISLAND_WORLD_METRES, Mesh, Vec2, Vec3, rng::Rng};

pub(super) const DESERT_GRID_SEGMENTS: usize = 128;
const GRID_SIDE: usize = DESERT_GRID_SEGMENTS + 1;

#[derive(Clone, Copy, Debug)]
pub(crate) struct DesertField {
    seed: u64,
    section_index: u32,
    section_count: u32,
    max_height: f32,
}

struct NoiseLayer {
    alongshore_cells: u32,
    inland_cells: u32,
    phase: [f64; 2],
    seed_salt: u64,
    amplitude: f64,
}

// Broad relief spans kilometre scales. Finer features have a shorter inland
// wavelength and enough samples to represent their slopes on the grid.
const HILLS_AND_DUNES: [NoiseLayer; 4] = [
    NoiseLayer {
        alongshore_cells: 1,
        inland_cells: 1,
        phase: [0.31, 0.47],
        seed_salt: 0x8a5c_a6ab_b176_c521,
        amplitude: 0.13,
    },
    NoiseLayer {
        alongshore_cells: 2,
        inland_cells: 3,
        phase: [0.67, 0.23],
        seed_salt: 0xf710_83b0_8b5a_3e51,
        amplitude: 0.055,
    },
    NoiseLayer {
        alongshore_cells: 4,
        inland_cells: 11,
        phase: [0.13, 0.71],
        seed_salt: 0x6af1_2056_9bf8_164d,
        amplitude: 0.026,
    },
    NoiseLayer {
        alongshore_cells: 7,
        inland_cells: 17,
        phase: [0.39, 0.59],
        seed_salt: 0xdac2_288c_df45_31db,
        amplitude: 0.008,
    },
];

impl DesertField {
    pub(crate) const fn new(
        seed: u64,
        section_index: u32,
        section_count: u32,
        max_height: f32,
    ) -> Self {
        Self {
            seed,
            section_index,
            section_count,
            max_height,
        }
    }

    /// The signed distance starts at the coastal back edge and increases inland.
    pub(crate) fn height(self, x: f32, inland_metres: f64) -> f32 {
        let inland = inland_metres / f64::from(ISLAND_WORLD_METRES);
        self.sample(f64::from(x), 0, inland).x as f32
    }

    pub(crate) fn normal(self, x: f32, inland_metres: f64) -> Vec3 {
        let inland = inland_metres / f64::from(ISLAND_WORLD_METRES);
        surface_normal(self.sample(f64::from(x), 0, inland))
    }

    /// Returns height and its two derivatives in normalized section coordinates.
    fn sample(self, x: f64, inland_row: i64, local_inland: f64) -> DVec3 {
        let period = f64::from(self.section_count);
        let x = (f64::from(self.section_index) + x).rem_euclid(period);
        // Canonicalize shared row endpoints before sampling. Keep the integer row
        // separate so distant sampling never loses the fractional dune coordinate.
        let extra_rows = local_inland.floor();
        let row = inland_row.wrapping_add(extra_rows as i64);
        let y = local_inland - extra_rows;
        HILLS_AND_DUNES
            .iter()
            .fold(DVec3::new(0.24, 0.0, 0.0), |surface, layer| {
                surface + layer.sample(self.seed, self.section_count, x, row, y)
            })
            * f64::from(self.max_height)
    }

    /// Interpolates the rendered triangles at a normalized tile position.
    pub(crate) fn mesh_height_metres(self, inland_row: i64, x: f32, y: f32) -> f32 {
        let segments = DESERT_GRID_SEGMENTS as f64;
        let grid_x = f64::from(x) * segments;
        let grid_y = f64::from(y) * segments;
        let column = grid_x.floor().min(segments - 1.0);
        let row = grid_y.floor().min(segments - 1.0);
        let dx = grid_x - column;
        let dy = grid_y - row;
        let height = |x: f64, y: f64| {
            // Convert vertices to world metres at the same precision as Unity.
            let surface = self.sample(x / segments, inland_row, y / segments);
            f64::from(surface.x as f32 * ISLAND_WORLD_METRES)
        };
        let east = height(column + 1.0, row);
        let inland = height(column, row + 1.0);
        if dx + dy <= 1.0 {
            let origin = height(column, row);
            (origin * (1.0 - dx - dy) + east * dx + inland * dy) as f32
        } else {
            let opposite = height(column + 1.0, row + 1.0);
            (opposite * (dx + dy - 1.0) + east * (1.0 - dy) + inland * (1.0 - dx)) as f32
        }
    }

    pub(crate) fn mesh(self, inland_row: i64) -> Mesh {
        let vertex_count = GRID_SIDE * GRID_SIDE;
        let mut mesh = Mesh {
            vertices: Vec::with_capacity(vertex_count),
            normals: Vec::with_capacity(vertex_count),
            triangles: Vec::with_capacity(DESERT_GRID_SEGMENTS * DESERT_GRID_SEGMENTS * 6),
            uv: Vec::with_capacity(vertex_count),
        };
        for row in 0..GRID_SIDE {
            let y = row as f32 / DESERT_GRID_SEGMENTS as f32;
            for column in 0..GRID_SIDE {
                let x = column as f32 / DESERT_GRID_SEGMENTS as f32;
                let surface = self.sample(f64::from(x), inland_row, f64::from(y));
                mesh.vertices.push(Vec3::new(x, y, surface.x as f32));
                mesh.normals.push(surface_normal(surface));
                mesh.uv.push(Vec2::new(x, y) * ISLAND_WORLD_METRES);
            }
        }
        for row in 0..DESERT_GRID_SEGMENTS {
            for column in 0..DESERT_GRID_SEGMENTS {
                let origin = (row * GRID_SIDE + column) as u32;
                let inland = origin + GRID_SIDE as u32;
                mesh.triangles.extend_from_slice(&[
                    origin,
                    origin + 1,
                    inland,
                    origin + 1,
                    inland + 1,
                    inland,
                ]);
            }
        }
        mesh
    }
}

impl NoiseLayer {
    fn sample(&self, seed: u64, section_count: u32, x: f64, row: i64, y: f64) -> DVec3 {
        let alongshore_scale = f64::from(self.alongshore_cells);
        let inland_scale = f64::from(self.inland_cells);
        let x = x.mul_add(alongshore_scale, self.phase[0]);
        let y = y.mul_add(inland_scale, self.phase[1]);
        let x_floor = x.floor();
        let y_floor = y.floor();
        let period = u64::from(self.alongshore_cells) * u64::from(section_count);
        let x0 = x_floor as u64 % period;
        let x1 = (x0 + 1) % period;
        let y0 = row
            .wrapping_mul(i64::from(self.inland_cells))
            .wrapping_add(y_floor as i64);
        let y1 = y0.wrapping_add(1);
        let seed = seed ^ self.seed_salt;
        let first_left = lattice(seed, x0, y0);
        let first_right = lattice(seed, x1, y0);
        let second_left = lattice(seed, x0, y1);
        let second_right = lattice(seed, x1, y1);
        let (alongshore, alongshore_slope) = smooth_weight(x - x_floor);
        let (inland, inland_slope) = smooth_weight(y - y_floor);
        let first_run = first_right - first_left;
        let second_run = second_right - second_left;
        let first = first_run.mul_add(alongshore, first_left);
        let second = second_run.mul_add(alongshore, second_left);
        let inland_run = second - first;
        DVec3::new(
            inland_run.mul_add(inland, first),
            (second_run - first_run).mul_add(inland, first_run)
                * alongshore_slope
                * alongshore_scale,
            inland_run * inland_slope * inland_scale,
        ) * self.amplitude
    }
}

fn surface_normal(surface: DVec3) -> Vec3 {
    DVec3::new(-surface.y, -surface.z, 1.0)
        .normalize()
        .as_vec3()
}

fn lattice(seed: u64, x: u64, y: i64) -> f64 {
    let key = seed
        ^ x.wrapping_mul(0x9e37_79b9_7f4a_7c15)
        ^ y.cast_unsigned().wrapping_mul(0x85eb_ca6b_27d4_eb2f);
    f64::from(Rng::new(key).range(-1.0, 1.0))
}

fn smooth_weight(t: f64) -> (f64, f64) {
    (t * t * (3.0 - 2.0 * t), 6.0 * t * (1.0 - t))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desert_grid_shares_coastal_samples_and_has_upward_winding() {
        let field = DesertField::new(499, 2, 8, 0.2);
        let grid = field.mesh(0);
        assert_eq!(grid.vertices.len(), 16_641);
        assert_eq!(grid.triangles.len(), 98_304);
        assert_eq!(grid.uv[0], Vec2::ZERO);
        assert_eq!(grid.uv[grid.uv.len() - 1], Vec2::splat(ISLAND_WORLD_METRES));
        for (&point, &normal) in grid.vertices[..GRID_SIDE]
            .iter()
            .zip(&grid.normals[..GRID_SIDE])
        {
            assert_eq!(point.z, field.height(point.x, 0.0));
            assert_eq!(normal, field.normal(point.x, 0.0));
        }
        assert!(grid.triangles.chunks_exact(3).all(|indices| {
            let a = grid.vertices[indices[0] as usize];
            let b = grid.vertices[indices[1] as usize];
            let c = grid.vertices[indices[2] as usize];
            (b - a).cross(c - a).z > 0.0
        }));
    }

    #[test]
    fn desert_rows_and_periodic_sections_have_identical_edges_at_long_distances() {
        let field = DesertField::new(42, 7, 8, 0.3);
        let first_section = DesertField::new(42, 0, 8, 0.3);
        for row in [0, 350_000_003, i64::MAX - 1] {
            let grid = field.mesh(row);
            let inland = field.mesh(row + 1);
            let right = first_section.mesh(row);
            for index in 0..GRID_SIDE {
                let top_index = (GRID_SIDE - 1) * GRID_SIDE + index;
                let right_index = index * GRID_SIDE + GRID_SIDE - 1;
                let left_index = index * GRID_SIDE;
                assert_eq!(grid.vertices[top_index].z, inland.vertices[index].z);
                assert_eq!(grid.normals[top_index], inland.normals[index]);
                assert_eq!(grid.vertices[right_index].z, right.vertices[left_index].z);
                assert_eq!(grid.normals[right_index], right.normals[left_index]);
            }
            let point = grid.vertices[GRID_SIDE / 2];
            let inward_index = GRID_SIDE * (GRID_SIDE / 2) + GRID_SIDE / 2;
            assert!((point.z - grid.vertices[inward_index].z).abs() > 0.001);
        }
    }

    #[test]
    fn desert_is_seeded_and_continuous_across_the_coastal_line() {
        let field = DesertField::new(42, 7, 8, 0.3);
        let other_seed = DesertField::new(43, 7, 8, 0.3);
        let x = 0.4;
        let height = field.height(x, 0.0);
        assert!(height > 0.0 && height < 0.3);
        assert!((0_u8..8).any(|index| {
            let x = f32::from(index) / 8.0;
            (field.height(x, 0.0) - other_seed.height(x, 0.0)).abs() > 0.005
        }));
        let normal = field.normal(x, 0.0);
        assert!((normal.length() - 1.0).abs() < 1.0e-6);
        let lower = field.height(x, -0.5);
        let upper = field.height(x, 0.5);
        let derivative = (upper - lower) * ISLAND_WORLD_METRES;
        assert!((-normal.y / normal.z - derivative).abs() < 1.0e-4);
    }
}
