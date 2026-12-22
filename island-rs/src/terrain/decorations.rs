use super::{
    GenerationMethod, ISLAND_WORLD_METRES, Mesh, Rng, StageTimer, Terrain, Vec2, Vec3,
    bin_coordinate, noise, sample_mesh_triangle,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decoration {
    Tree,
    Bush,
    Rock,
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Decorations {
    pub(super) trees: Vec<Vec3>,
    pub(super) bushes: Vec<Vec3>,
    pub(super) stone_vertices: Vec<u32>,
    /// Final mesh-space bounding spheres: XYZ centre, W radius, normalized.
    pub(crate) boulders: Vec<crate::Vec4>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SettledRock {
    pub(crate) anchor: Vec3,
    pub(crate) normal: Vec3,
    pub(crate) radius: f32,
    pub(crate) boulder: bool,
    pub(crate) appearance_id: u32,
}

// Budget by physical cliff area, independently of mesh resolution. The ceiling
// bounds simulation and mesh costs even on unusually mountainous terrain.
// Calibrated against settled counts separately because a larger proportion
// of drops on coastal strips reach suitable ground.
const ISLAND_SQUARE_METRES_PER_DROP: f64 = 2.8;
const COAST_SQUARE_METRES_PER_DROP: f64 = 7.2;
const MAX_ROCK_DROPS: usize = 114_688;
const LARGE_BOULDER_APPEARANCE_FLAG: u32 = 1 << 31;
const LARGE_BOULDER_DROP_DOMAIN: u64 = 0x626f_756c_6465_7273;
const LARGE_BOULDER_POPULATION_DIVISOR: usize = 32;
const LARGE_BOULDER_MINIMUM_DIAMETER_METRES: f32 = 2.0;
const LARGE_BOULDER_MAXIMUM_DIAMETER_METRES: f32 = 6.0;
pub(super) const ROCK_DROP_MINIMUM_HEIGHT: f32 = 2.0 / ISLAND_WORLD_METRES;
pub(super) const ROCK_DROP_MAXIMUM_HEIGHT: f32 = 14.0 / ISLAND_WORLD_METRES;
pub(super) const ROCK_DROP_NOISE_SCALE: f32 = 72.0;
pub(super) const ROCK_DROP_NOISE_OCTAVES: u8 = 4;
pub(super) const ROCK_DROP_NOISE_CONTRAST: f32 = 0.65;
pub(super) const ROCK_DROP_NOISE_MINIMUM_DENSITY: f32 = 0.15;
pub(super) const ROCK_INITIAL_HORIZONTAL_SPEED: f32 = 1.5 / ISLAND_WORLD_METRES;
pub(super) const ROCK_GRAVITY: f32 = 9.81 / ISLAND_WORLD_METRES;
pub(super) const ROCK_SIMULATION_STEP: f32 = 1.0 / 60.0;
pub(super) const ROCK_SIMULATION_STEPS: usize = 360;
pub(super) const ROCK_CONTACT_DAMPING: f32 = 0.985;
pub(super) const ROCK_RESTITUTION: f32 = 0.04;
pub(super) const ROCK_SLEEP_SPEED: f32 = 0.06 / ISLAND_WORLD_METRES;
pub(super) const ROCK_WAKE_SPEED: f32 = 0.20 / ISLAND_WORLD_METRES;
pub(super) const ROCK_SLEEP_STEPS: u8 = 24;
pub(super) const ROCK_COLLISION_GRID_DIMENSION: usize = 256;
pub(super) const ROCK_MINIMUM_SETTLED_NORMAL_Z: f32 = 0.906_307_8;
const ROCK_MAXIMUM_WATER_DEPTH: f32 = 10.0 / ISLAND_WORLD_METRES;
pub(super) const ROCK_DROP_SOURCE_MAXIMUM_NORMAL_Z: f32 = std::f32::consts::FRAC_1_SQRT_2;
pub(super) const ROCK_APPEARANCE_DOMAIN: u64 = 0xd1b5_4a32_d192_ed03;
pub(super) const ROCK_DROP_NOISE_DOMAIN: u64 = 0x3c6e_f372_fe94_f82b;
pub(super) const ROCK_STONE_MINIMUM_DIAMETER_METRES: f32 = 0.10;
pub(super) const ROCK_STONE_MAXIMUM_DIAMETER_METRES: f32 = 0.30;
pub(super) const ROCK_BOULDER_MINIMUM_DIAMETER_METRES: f32 = 0.30;
pub(super) const ROCK_BOULDER_MAXIMUM_DIAMETER_METRES: f32 = 0.60;

impl Decorations {
    #[must_use]
    pub fn trees(&self) -> &[Vec3] {
        &self.trees
    }

    #[must_use]
    pub fn bushes(&self) -> &[Vec3] {
        &self.bushes
    }

    pub(super) fn stone_vertices(&self) -> &[u32] {
        &self.stone_vertices
    }

    pub(super) fn set_tree_anchors(&mut self, anchors: impl IntoIterator<Item = Vec3>) {
        self.trees = anchors.into_iter().collect();
    }

    pub(super) fn generate(
        seed: u64,
        terrain: &Terrain,
        coastal_strip: bool,
        method: GenerationMethod,
    ) -> Result<(Self, Vec<SettledRock>), String> {
        let _timer = StageTimer::new("decorations.lazy");
        let (settled_rocks, stone_vertices) =
            generate_settled_rocks(seed, terrain, coastal_strip, method)?;
        let decorations = Self {
            stone_vertices,
            ..Self::default()
        };
        Ok((decorations, settled_rocks))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct RockBody {
    pub(super) centre: Vec3,
    pub(super) velocity: Vec3,
    pub(super) radius: f32,
    pub(super) appearance_id: u32,
    pub(super) supported: bool,
    pub(super) stable_support: bool,
    pub(super) quiet_steps: u8,
    pub(super) sleeping: bool,
}

pub(super) struct RockCollisionGrid {
    pub(super) dimension: usize,
    pub(super) counts: Vec<usize>,
    pub(super) offsets: Vec<usize>,
    pub(super) cursors: Vec<usize>,
    pub(super) body_indices: Vec<usize>,
}

impl RockCollisionGrid {
    pub(super) fn new(body_capacity: usize) -> Self {
        let dimension = ROCK_COLLISION_GRID_DIMENSION;
        Self {
            dimension,
            counts: vec![0; dimension * dimension],
            offsets: vec![0; dimension * dimension + 1],
            cursors: vec![0; dimension * dimension],
            body_indices: Vec::with_capacity(body_capacity),
        }
    }

    pub(super) fn rebuild(&mut self, bodies: &[RockBody]) {
        self.counts.fill(0);
        for body in bodies {
            let bin = self.bin(body.centre.truncate());
            self.counts[bin] += 1;
        }
        self.offsets[0] = 0;
        for (index, &count) in self.counts.iter().enumerate() {
            self.offsets[index + 1] = self.offsets[index] + count;
        }
        self.cursors
            .copy_from_slice(&self.offsets[..self.counts.len()]);
        self.body_indices.resize(bodies.len(), 0);
        for (index, body) in bodies.iter().enumerate() {
            let bin = self.bin(body.centre.truncate());
            self.body_indices[self.cursors[bin]] = index;
            self.cursors[bin] += 1;
        }
    }

    pub(super) fn bin(&self, point: Vec2) -> usize {
        let x = bin_coordinate(point.x, self.dimension);
        let y = bin_coordinate(point.y, self.dimension);
        y * self.dimension + x
    }
}

pub(super) fn generate_settled_rocks(
    seed: u64,
    terrain: &Terrain,
    coastal_strip: bool,
    method: GenerationMethod,
) -> Result<(Vec<SettledRock>, Vec<u32>), String> {
    let _timer = StageTimer::new("decorations.rock_settling");
    let mut bodies = spawn_rock_bodies(seed, &terrain.mesh, coastal_strip);
    if bodies.is_empty() {
        method.require_available()?;
        return Ok((Vec::new(), Vec::new()));
    }
    settle_rock_bodies(terrain, &mut bodies, method)?;

    let (rocks, stone_vertices) = terrain_supported_rocks(seed, terrain, &bodies);
    if method == GenerationMethod::Gpu && std::env::var_os("MOTU_GPU_ROCK_STATS").is_some() {
        eprintln!(
            "gpu-rock-output rocks={} stone_vertices={}",
            rocks.len(),
            stone_vertices.len(),
        );
    }
    Ok((rocks, stone_vertices))
}

/// Export terrain-supported bodies no deeper than 10 metres below sea level.
fn terrain_supported_rocks(
    seed: u64,
    terrain: &Terrain,
    bodies: &[RockBody],
) -> (Vec<SettledRock>, Vec<u32>) {
    let mut rocks = Vec::with_capacity(bodies.len());
    let mut stone_vertices = Vec::new();
    for body in bodies {
        if !body.supported || !body.centre.is_finite() {
            continue;
        }
        let point = body
            .centre
            .truncate()
            .clamp(Vec2::splat(0.01), Vec2::splat(0.99));
        let (terrain_height, normal) = terrain.sample_surface(point.x, point.y);
        if terrain_height < -ROCK_MAXIMUM_WATER_DEPTH || normal.z < ROCK_MINIMUM_SETTLED_NORMAL_Z {
            continue;
        }
        let Some((triangle, _)) =
            sample_mesh_triangle(&terrain.mesh, &terrain.triangle_index, point)
        else {
            continue;
        };
        let terrain_centre_height = terrain_height + body.radius / normal.z.max(0.2);
        // Sphere contacts can leave a rock resting on another sphere. The
        // deformed, embedded render mesh cannot preserve that support, so omit
        // the piled body before it contributes geometry or vegetation masks.
        if body.centre.z > terrain_centre_height + body.radius * 0.35 {
            continue;
        }
        stone_vertices.extend(triangle.map(|vertex| vertex as u32));
        if body.appearance_id & LARGE_BOULDER_APPEARANCE_FLAG != 0 {
            // Mark support across the footprint, not only under its centre, so
            // vegetation is excluded underneath the metre-scale rock body.
            for y in -2..=2 {
                for x in -2..=2 {
                    let offset = Vec2::new(x as f32, y as f32) * body.radius * 0.6;
                    if offset.length_squared() > (body.radius * 1.2).powi(2) {
                        continue;
                    }
                    let support = terrain.sample_support(point + offset);
                    stone_vertices.extend(support.triangle.map(|vertex| vertex as u32));
                }
            }
        }
        let anchor = point.extend(terrain_height);
        if !anchor.is_finite() {
            continue;
        }
        rocks.push(SettledRock {
            anchor,
            normal,
            radius: body.radius,
            boulder: rock_is_boulder(seed, body.appearance_id),
            appearance_id: body.appearance_id,
        });
    }
    stone_vertices.sort_unstable();
    stone_vertices.dedup();
    (rocks, stone_vertices)
}

#[cfg_attr(
    not(feature = "gpu-generation"),
    allow(
        clippy::unnecessary_wraps,
        reason = "the GPU implementation adds fallible device and readback work"
    )
)]
fn settle_rock_bodies(
    terrain: &Terrain,
    bodies: &mut [RockBody],
    method: GenerationMethod,
) -> Result<(), String> {
    if method == GenerationMethod::Gpu {
        #[cfg(feature = "gpu-generation")]
        {
            super::gpu_generation::simulate_rock_bodies_gpu(terrain, bodies)
                .map_err(|error| format!("GPU rock settling failed: {error}"))?;
            return Ok(());
        }
        #[cfg(not(feature = "gpu-generation"))]
        return method.require_available();
    }
    simulate_rock_bodies(terrain, bodies);
    Ok(())
}

fn rock_drop_budget(area_square_metres: f64, coastal_strip: bool) -> usize {
    let square_metres_per_drop = if coastal_strip {
        COAST_SQUARE_METRES_PER_DROP
    } else {
        ISLAND_SQUARE_METRES_PER_DROP
    };
    ((area_square_metres / square_metres_per_drop).round() as usize).min(MAX_ROCK_DROPS)
}

fn spawn_rock_bodies(seed: u64, mesh: &Mesh, coastal_strip: bool) -> Vec<RockBody> {
    let boulder_seed = seed ^ LARGE_BOULDER_DROP_DOMAIN;
    let mut area = 0.0;
    let mut weight = 0.0;
    let mut boulder_weight = 0.0;
    // The two noise fields affect where rocks fall, never the island's budget.
    for face in rock_drop_faces(mesh) {
        area += face.area;
        weight += face.weight(seed);
        boulder_weight += face.weight(boulder_seed);
    }
    let target = rock_drop_budget(area * f64::from(ISLAND_WORLD_METRES).powi(2), coastal_strip);
    let boulders = target / LARGE_BOULDER_POPULATION_DIVISOR;
    let mut bodies = Vec::with_capacity(target + boulders);
    append_rock_bodies(&mut bodies, mesh, seed, target, weight, 0);
    append_rock_bodies(
        &mut bodies,
        mesh,
        boulder_seed,
        boulders,
        boulder_weight,
        LARGE_BOULDER_APPEARANCE_FLAG,
    );
    bodies
}

fn append_rock_bodies(
    bodies: &mut Vec<RockBody>,
    mesh: &Mesh,
    seed: u64,
    target: usize,
    total_weight: f64,
    appearance_offset: u32,
) {
    if target == 0 || !total_weight.is_finite() || total_weight <= 0.0 {
        return;
    }

    let start = bodies.len();
    let mut rng = Rng::new(seed ^ 0x6a09_e667_f3bc_c909);
    let mut cumulative_target = f64::from(rng.unit());
    let mut allocated = 0_usize;
    for face in rock_drop_faces(mesh) {
        cumulative_target += target as f64 * face.weight(seed) / total_weight;
        let allocated_through_face = (cumulative_target.floor() as usize).min(target);
        let count = allocated_through_face.saturating_sub(allocated);
        allocated = allocated_through_face;
        let [a, b, c] = face.vertices;
        for _ in 0..count {
            let surface = sample_triangle(a, b, c, &mut rng);
            let point = surface.truncate();
            if surface.z <= 0.001 || !surface.is_finite() || !inside_decoration_bounds(point) {
                continue;
            }
            let appearance_id = appearance_offset | (bodies.len() - start) as u32;
            let radius = rock_collision_radius(seed, appearance_id);
            let drop_height = rng.range(ROCK_DROP_MINIMUM_HEIGHT, ROCK_DROP_MAXIMUM_HEIGHT);
            bodies.push(RockBody {
                centre: point.extend(
                    surface.z + radius + drop_height + rng.range(0.0, 1.0 / ISLAND_WORLD_METRES),
                ),
                velocity: Vec3::new(
                    rng.range(
                        -ROCK_INITIAL_HORIZONTAL_SPEED,
                        ROCK_INITIAL_HORIZONTAL_SPEED,
                    ),
                    rng.range(
                        -ROCK_INITIAL_HORIZONTAL_SPEED,
                        ROCK_INITIAL_HORIZONTAL_SPEED,
                    ),
                    0.0,
                ),
                radius,
                appearance_id,
                supported: false,
                stable_support: false,
                quiet_steps: 0,
                sleeping: false,
            });
        }
    }
}

struct RockDropFace {
    vertices: [Vec3; 3],
    centroid: Vec2,
    area: f64,
}

impl RockDropFace {
    fn weight(&self, seed: u64) -> f64 {
        let noise = noise::fractal(
            seed ^ ROCK_DROP_NOISE_DOMAIN,
            self.centroid.x * ROCK_DROP_NOISE_SCALE,
            self.centroid.y * ROCK_DROP_NOISE_SCALE,
            ROCK_DROP_NOISE_OCTAVES,
        );
        self.area * f64::from(rock_drop_noise_density(noise))
    }
}

fn rock_drop_faces(mesh: &Mesh) -> impl Iterator<Item = RockDropFace> {
    mesh.triangles.chunks_exact(3).filter_map(|triangle| {
        let [a, b, c] =
            [triangle[0], triangle[1], triangle[2]].map(|vertex| mesh.vertices[vertex as usize]);
        if a.z.min(b.z).min(c.z) <= 0.001 {
            return None;
        }
        let area_normal = (b - a).cross(c - a);
        let doubled_area = area_normal.length();
        if !doubled_area.is_finite()
            || doubled_area <= f32::EPSILON
            || !is_rock_drop_source(area_normal / doubled_area)
        {
            return None;
        }
        let centroid = ((a + b + c) / 3.0).truncate();
        inside_decoration_bounds(centroid).then_some(RockDropFace {
            vertices: [a, b, c],
            centroid,
            area: f64::from(doubled_area) * 0.5,
        })
    })
}

pub(super) fn rock_drop_noise_density(noise: f32) -> f32 {
    let contrasted = noise.mul_add(ROCK_DROP_NOISE_CONTRAST, 0.5).clamp(0.0, 1.0);
    (1.0 - ROCK_DROP_NOISE_MINIMUM_DENSITY)
        .mul_add(contrasted.powi(2), ROCK_DROP_NOISE_MINIMUM_DENSITY)
}

pub(super) fn sample_triangle(a: Vec3, b: Vec3, c: Vec3, rng: &mut Rng) -> Vec3 {
    let radial = rng.unit().sqrt();
    let along = rng.unit();
    a * (1.0 - radial) + b * (radial * (1.0 - along)) + c * (radial * along)
}

pub(super) fn rock_collision_radius(seed: u64, appearance_id: u32) -> f32 {
    rock_appearance(seed, appearance_id).1
}

fn rock_is_boulder(seed: u64, appearance_id: u32) -> bool {
    rock_appearance(seed, appearance_id).0
}

fn rock_appearance(seed: u64, appearance_id: u32) -> (bool, f32) {
    let state = (u64::from(seed as u32) << 32) ^ u64::from(appearance_id) ^ ROCK_APPEARANCE_DOMAIN;
    let mut rng = Rng::new(state);
    if appearance_id & LARGE_BOULDER_APPEARANCE_FLAG != 0 {
        let diameter = rng.range(
            LARGE_BOULDER_MINIMUM_DIAMETER_METRES,
            LARGE_BOULDER_MAXIMUM_DIAMETER_METRES,
        );
        return (true, diameter * 0.5 / ISLAND_WORLD_METRES);
    }
    let is_boulder = rng.unit() < 0.15;
    let _prototype = rng.unit();
    let diameter_metres = if is_boulder {
        rng.range(
            ROCK_BOULDER_MINIMUM_DIAMETER_METRES,
            ROCK_BOULDER_MAXIMUM_DIAMETER_METRES,
        )
    } else {
        rng.range(
            ROCK_STONE_MINIMUM_DIAMETER_METRES,
            ROCK_STONE_MAXIMUM_DIAMETER_METRES,
        )
    };
    (is_boulder, diameter_metres * 0.5 / ISLAND_WORLD_METRES)
}

pub(super) fn is_rock_drop_source(normal: Vec3) -> bool {
    normal.is_finite() && normal.z.abs() <= ROCK_DROP_SOURCE_MAXIMUM_NORMAL_Z
}

pub(super) fn inside_decoration_bounds(point: Vec2) -> bool {
    (0.01..=0.99).contains(&point.x) && (0.01..=0.99).contains(&point.y)
}

pub(super) fn simulate_rock_bodies(terrain: &Terrain, bodies: &mut [RockBody]) {
    // Terrain is immutable and body order is fixed throughout this simulation.
    // Discard the samples with the solver; nothing is stored on the island.
    let mut contacts = vec![RockTerrainContact::default(); bodies.len()];
    let mut grid = RockCollisionGrid::new(bodies.len());
    for _ in 0..ROCK_SIMULATION_STEPS {
        if bodies.iter().all(|body| body.sleeping) {
            break;
        }
        for (body, contact) in bodies.iter_mut().zip(&mut contacts) {
            body.supported = false;
            body.stable_support = false;
            if body.sleeping {
                body.supported = true;
                body.stable_support = true;
                continue;
            }
            body.velocity.z -= ROCK_GRAVITY * ROCK_SIMULATION_STEP;
            body.velocity *= 0.999_5;
            body.centre += body.velocity * ROCK_SIMULATION_STEP;
            constrain_rock_to_island(body);
            contact.resolve(terrain, body);
        }
        grid.rebuild(bodies);
        resolve_rock_body_contacts(bodies, &grid);
        for (body, contact) in bodies.iter_mut().zip(&mut contacts) {
            contact.resolve(terrain, body);
            if body.stable_support && body.velocity.length_squared() <= ROCK_SLEEP_SPEED.powi(2) {
                body.quiet_steps = body.quiet_steps.saturating_add(1);
                if body.quiet_steps >= ROCK_SLEEP_STEPS {
                    body.velocity = Vec3::ZERO;
                    body.sleeping = true;
                }
            } else {
                body.quiet_steps = 0;
            }
        }
    }
}

pub(super) fn constrain_rock_to_island(body: &mut RockBody) {
    let minimum = 0.01 + body.radius;
    let maximum = 0.99 - body.radius;
    for axis in 0..2 {
        if body.centre[axis] < minimum {
            body.centre[axis] = minimum;
            body.velocity[axis] = body.velocity[axis].abs() * ROCK_RESTITUTION;
        } else if body.centre[axis] > maximum {
            body.centre[axis] = maximum;
            body.velocity[axis] = -body.velocity[axis].abs() * ROCK_RESTITUTION;
        }
    }
}

#[derive(Clone, Copy, Default)]
struct RockTerrainContact {
    sample: Option<(Vec2, f32, Vec3)>,
}

impl RockTerrainContact {
    fn resolve(&mut self, terrain: &Terrain, body: &mut RockBody) {
        let point = body.centre.truncate();
        let (height, normal) = match self.sample {
            Some((previous, height, normal))
                if previous.x.to_bits() == point.x.to_bits()
                    && previous.y.to_bits() == point.y.to_bits() =>
            {
                (height, normal)
            }
            _ => {
                let (height, normal) = terrain.sample_surface(point.x, point.y);
                self.sample = Some((point, height, normal));
                (height, normal)
            }
        };
        resolve_rock_surface_contact(body, height, normal);
    }
}

fn resolve_rock_surface_contact(body: &mut RockBody, height: f32, normal: Vec3) {
    let contact_height = height + body.radius / normal.z.max(0.2);
    if body.centre.z > contact_height {
        return;
    }
    body.centre.z = contact_height;
    let normal_velocity = body.velocity.dot(normal);
    if normal_velocity < 0.0 {
        body.velocity -= normal * ((1.0 + ROCK_RESTITUTION) * normal_velocity);
    }
    let remaining_normal_velocity = body.velocity.dot(normal).max(0.0);
    let tangent_velocity = body.velocity - normal * body.velocity.dot(normal);
    body.velocity = normal * remaining_normal_velocity + tangent_velocity * ROCK_CONTACT_DAMPING;
    body.supported = true;
    body.stable_support = normal.z >= ROCK_MINIMUM_SETTLED_NORMAL_Z;
}

pub(super) fn resolve_rock_body_contacts(bodies: &mut [RockBody], grid: &RockCollisionGrid) {
    for first in 0..bodies.len() {
        let point = bodies[first].centre.truncate();
        let origin_x = bin_coordinate(point.x, grid.dimension);
        let origin_y = bin_coordinate(point.y, grid.dimension);
        let minimum_x = origin_x.saturating_sub(1);
        let maximum_x = (origin_x + 1).min(grid.dimension - 1);
        let minimum_y = origin_y.saturating_sub(1);
        let maximum_y = (origin_y + 1).min(grid.dimension - 1);
        for y in minimum_y..=maximum_y {
            for x in minimum_x..=maximum_x {
                let bin = y * grid.dimension + x;
                for &second in &grid.body_indices[grid.offsets[bin]..grid.offsets[bin + 1]] {
                    if second <= first {
                        continue;
                    }
                    let (left, right) = bodies.split_at_mut(second);
                    resolve_rock_pair(&mut left[first], &mut right[0]);
                }
            }
        }
    }
}

pub(super) fn resolve_rock_pair(first: &mut RockBody, second: &mut RockBody) {
    let offset = second.centre - first.centre;
    let minimum_distance = first.radius + second.radius;
    let distance_squared = offset.length_squared();
    if distance_squared >= minimum_distance * minimum_distance {
        return;
    }
    let distance = distance_squared.sqrt();
    let normal = if distance > f32::EPSILON {
        offset / distance
    } else if first.appearance_id <= second.appearance_id {
        Vec3::X
    } else {
        -Vec3::X
    };
    let relative_normal_velocity = (second.velocity - first.velocity).dot(normal);
    if relative_normal_velocity < -ROCK_WAKE_SPEED {
        first.sleeping = false;
        second.sleeping = false;
    }
    let first_inverse_mass = (!first.sleeping).then(|| 1.0 / first.radius.powi(3));
    let second_inverse_mass = (!second.sleeping).then(|| 1.0 / second.radius.powi(3));
    let inverse_mass_sum = first_inverse_mass.unwrap_or(0.0) + second_inverse_mass.unwrap_or(0.0);
    if inverse_mass_sum <= f32::EPSILON {
        return;
    }
    let overlap = minimum_distance - distance;
    if let Some(inverse_mass) = first_inverse_mass {
        first.centre -= normal * (overlap * inverse_mass / inverse_mass_sum);
    }
    if let Some(inverse_mass) = second_inverse_mass {
        second.centre += normal * (overlap * inverse_mass / inverse_mass_sum);
    }
    if relative_normal_velocity < 0.0 {
        let impulse = -(1.0 + ROCK_RESTITUTION) * relative_normal_velocity / inverse_mass_sum;
        if let Some(inverse_mass) = first_inverse_mass {
            first.velocity -= normal * (impulse * inverse_mass);
        }
        if let Some(inverse_mass) = second_inverse_mass {
            second.velocity += normal * (impulse * inverse_mass);
        }
    }
    if normal.z > 0.35 {
        second.supported = true;
        second.stable_support |= first.stable_support;
    } else if normal.z < -0.35 {
        first.supported = true;
        first.stable_support |= second.stable_support;
    }
}

#[cfg(test)]
mod decoration_tests {
    use super::super::{Island, IslandOptions};
    use super::*;

    #[test]
    pub(super) fn drop_sources_are_steep_faces() {
        assert!(is_rock_drop_source(Vec3::new(0.8, 0.0, 0.6)));
        assert!(is_rock_drop_source(Vec3::X));
        assert!(!is_rock_drop_source(Vec3::new(0.6, 0.0, 0.8)));
        assert!(!is_rock_drop_source(Vec3::Z));
        assert!(!is_rock_drop_source(Vec3::splat(f32::NAN)));
    }

    #[test]
    fn rock_drop_budget_scales_with_area_and_caps_both_populations() {
        for (coast, area_per_drop) in [(false, 2.8), (true, 7.2)] {
            assert_eq!(rock_drop_budget(0.0, coast), 0);
            assert_eq!(rock_drop_budget(area_per_drop * 0.25, coast), 0);
            assert_eq!(rock_drop_budget(area_per_drop * 256.0, coast), 256);
            assert_eq!(rock_drop_budget(area_per_drop * 512.0, coast), 512);
            assert_eq!(rock_drop_budget(4_000_000.0, coast), 114_688);
        }

        let cliff = Mesh {
            vertices: vec![
                Vec3::new(0.1, 0.1, 0.01),
                Vec3::new(0.9, 0.1, 0.01),
                Vec3::new(0.1, 0.1, 0.8),
            ],
            triangles: vec![0, 1, 2],
            ..Mesh::default()
        };
        let drops = spawn_rock_bodies(19, &cliff, true);
        assert_eq!(drops.len(), 114_688 + 3_584);
        assert_eq!(drops[114_688].appearance_id, LARGE_BOULDER_APPEARANCE_FLAG);
    }

    #[test]
    fn rock_budget_uses_true_surface_area_independent_of_tessellation_and_noise() {
        // A vertical 40 x 20 metre triangle has zero horizontal footprint.
        let mut mesh = Mesh {
            vertices: vec![
                Vec3::new(0.2, 0.2, 0.1),
                Vec3::new(0.22, 0.2, 0.1),
                Vec3::new(0.2, 0.2, 0.11),
                Vec3::new(0.21, 0.2, 0.1),
            ],
            triangles: vec![0, 1, 2],
            ..Mesh::default()
        };

        let ordinary = rock_drop_budget(400.0, false);
        let expected = ordinary + ordinary / LARGE_BOULDER_POPULATION_DIVISOR;
        assert_eq!(spawn_rock_bodies(2018, &mesh, false).len(), expected);
        mesh.triangles = vec![0, 3, 2, 3, 1, 2];
        assert_eq!(spawn_rock_bodies(2019, &mesh, false).len(), expected);
    }

    #[test]
    fn flat_submerged_degenerate_and_border_faces_contribute_no_drops() {
        let mut mesh = Mesh {
            vertices: vec![
                Vec3::new(0.2, 0.2, 0.1),
                Vec3::new(0.3, 0.2, 0.1),
                Vec3::new(0.2, 0.21, 0.1),
            ],
            triangles: vec![0, 1, 2, 0, 0, 2],
            ..Mesh::default()
        };
        assert!(spawn_rock_bodies(1, &mesh, false).is_empty());
        mesh.vertices[2].z = -0.01;
        assert!(spawn_rock_bodies(1, &mesh, false).is_empty());
        mesh.vertices[2].z = 0.2;
        for vertex in &mut mesh.vertices {
            vertex.y = 0.005;
        }
        assert!(spawn_rock_bodies(1, &mesh, false).is_empty());
    }

    #[test]
    pub(super) fn drop_noise_keeps_low_regions_eligible_and_strengthens_dense_regions() {
        let low = rock_drop_noise_density(-1.0);
        let middle = rock_drop_noise_density(0.0);
        let high = rock_drop_noise_density(1.0);

        assert!((low - 0.15).abs() < f32::EPSILON);
        assert!(low < middle && middle < high);
        assert!((high - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    pub(super) fn triangle_sampling_stays_inside_the_source_face() {
        let a = Vec3::new(0.0, 0.0, 0.0);
        let b = Vec3::new(1.0, 0.0, 0.0);
        let c = Vec3::new(0.0, 1.0, 0.0);
        let mut rng = crate::rng::Rng::new(2018);

        for _ in 0..64 {
            let point = sample_triangle(a, b, c, &mut rng);
            assert!(point.x >= 0.0 && point.y >= 0.0 && point.x + point.y <= 1.0);
        }
    }

    #[test]
    pub(super) fn collision_radius_matches_the_unity_size_ranges_deterministically() {
        let first = rock_collision_radius(2018, 7);
        let second = rock_collision_radius(2018, 7);
        assert_eq!(first.to_bits(), second.to_bits());
        assert!(
            (0.05 / super::ISLAND_WORLD_METRES..=0.30 / super::ISLAND_WORLD_METRES)
                .contains(&first)
        );
    }

    #[test]
    fn large_boulders_use_the_same_steep_face_drops_with_a_separate_size_domain() {
        let terrain = Terrain::new(Mesh {
            vertices: vec![
                Vec3::new(0.2, 0.2, 0.02),
                Vec3::new(0.3, 0.2, 0.02),
                Vec3::new(0.2, 0.22, 0.06),
            ],
            normals: vec![Vec3::new(0.0, -0.8, 1.0).normalize(); 3],
            triangles: vec![0, 1, 2],
            ..Mesh::default()
        });
        let first = spawn_rock_bodies(19, &terrain.mesh, false);
        assert_eq!(first, spawn_rock_bodies(19, &terrain.mesh, false));
        let (ordinary, large) = first.split_at(
            first.partition_point(|body| body.appearance_id & LARGE_BOULDER_APPEARANCE_FLAG == 0),
        );
        assert!(!large.is_empty());
        assert_eq!(
            large.len(),
            ordinary.len() / LARGE_BOULDER_POPULATION_DIVISOR
        );
        assert_eq!(large[0].appearance_id, LARGE_BOULDER_APPEARANCE_FLAG);
        for rock in large {
            let diameter = rock.radius * 2.0 * ISLAND_WORLD_METRES;
            assert!((2.0..=6.0).contains(&diameter));
            assert!(rock.centre.z > terrain.sample(rock.centre.x, rock.centre.y) + rock.radius);
        }
        // CPU and GPU contacts search adjacent cells. The largest pair's diameter
        // must fit one cell, or both solvers need a wider neighbour search.
        assert!(
            LARGE_BOULDER_MAXIMUM_DIAMETER_METRES / ISLAND_WORLD_METRES
                < 1.0 / ROCK_COLLISION_GRID_DIMENSION as f32
        );
        assert!(
            ordinary
                .iter()
                .all(|body| body.radius < 0.31 / ISLAND_WORLD_METRES)
        );
    }

    #[test]
    pub(super) fn terrain_contact_lifts_a_falling_body_onto_the_surface() {
        let terrain = Terrain::new(Mesh {
            vertices: vec![
                Vec3::new(0.0, 0.0, 0.1),
                Vec3::new(1.0, 0.0, 0.1),
                Vec3::new(0.0, 1.0, 0.1),
            ],
            normals: vec![Vec3::Z; 3],
            triangles: vec![0, 1, 2],
            uv: Vec::new(),
        });
        let mut body = body(0, Vec3::new(0.25, 0.25, 0.05), 0.01);
        body.velocity.z = -0.1;

        resolve_rock_terrain_contact(&terrain, &mut body);

        assert!((body.centre.z - 0.11).abs() < 1.0e-6);
        assert!(body.supported);
        assert!(body.velocity.z >= 0.0);
    }

    #[test]
    pub(super) fn body_contact_separates_overlapping_rocks_and_supports_the_upper_one() {
        let mut lower = body(0, Vec3::new(0.5, 0.5, 0.1), 0.01);
        lower.sleeping = true;
        let mut upper = body(1, Vec3::new(0.5, 0.5, 0.115), 0.01);
        upper.velocity.z = -0.01;

        resolve_rock_pair(&mut lower, &mut upper);

        assert!(lower.centre.distance(upper.centre) >= 0.02 - 1.0e-6);
        assert!(upper.supported);
    }

    #[test]
    fn stacked_stones_and_boulders_are_discarded_before_export() {
        let terrain = Terrain::new(Mesh {
            vertices: vec![
                Vec3::new(0.0, 0.0, 0.1),
                Vec3::new(1.0, 0.0, 0.1),
                Vec3::new(0.0, 1.0, 0.1),
            ],
            normals: vec![Vec3::Z; 3],
            triangles: vec![0, 1, 2],
            ..Mesh::default()
        });
        // Exercise both visual-only stones and metre-scale collider boulders.
        for radius in [0.1 / ISLAND_WORLD_METRES, 2.0 / ISLAND_WORLD_METRES] {
            let mut lower = body(0, Vec3::new(0.25, 0.25, 0.1 + radius), radius);
            resolve_rock_terrain_contact(&terrain, &mut lower);
            lower.sleeping = true;
            let mut upper = body(
                LARGE_BOULDER_APPEARANCE_FLAG,
                lower.centre + Vec3::Z * (radius * 1.5),
                radius,
            );
            resolve_rock_pair(&mut lower, &mut upper);
            assert!(upper.supported, "the solver treats a pile as supported");

            let (rocks, stone_vertices) = terrain_supported_rocks(2018, &terrain, &[upper]);
            assert!(
                rocks.is_empty(),
                "piled bodies must not create render meshes or colliders"
            );
            assert!(
                stone_vertices.is_empty(),
                "discarded rocks must not hide vegetation"
            );

            let (rocks, stone_vertices) = terrain_supported_rocks(2018, &terrain, &[lower, upper]);
            assert_eq!(rocks.len(), 1);
            assert_eq!(rocks[0].appearance_id, lower.appearance_id);
            assert!((rocks[0].anchor.z - 0.1).abs() < 1.0e-7);
            assert_eq!(stone_vertices, [0, 1, 2]);
        }
    }

    #[test]
    fn neighbouring_terrain_supported_rocks_are_retained_on_slopes() {
        let slope = 0.2;
        let normal = Vec3::new(-slope, 0.0, 1.0).normalize();
        let terrain = Terrain::new(Mesh {
            vertices: vec![
                Vec3::new(0.0, 0.0, 0.1),
                Vec3::new(1.0, 0.0, 0.1 + slope),
                Vec3::new(0.0, 1.0, 0.1),
            ],
            normals: vec![normal; 3],
            triangles: vec![0, 1, 2],
            ..Mesh::default()
        });
        let mut bodies = [
            body(0, Vec3::new(0.25, 0.25, 0.0), 0.1 / ISLAND_WORLD_METRES),
            body(
                LARGE_BOULDER_APPEARANCE_FLAG,
                Vec3::new(0.26, 0.25, 0.0),
                2.0 / ISLAND_WORLD_METRES,
            ),
        ];
        for body in &mut bodies {
            resolve_rock_terrain_contact(&terrain, body);
        }
        let (rocks, stone_vertices) = terrain_supported_rocks(2018, &terrain, &bodies);
        assert_eq!(rocks.len(), 2);
        assert!(!stone_vertices.is_empty());
        for rock in &rocks {
            assert!((rock.anchor.z - terrain.sample(rock.anchor.x, rock.anchor.y)).abs() < 1.0e-7);
            assert_eq!(rock.normal, normal);
        }
    }

    #[test]
    fn stones_and_boulders_deeper_than_ten_metres_are_discarded_before_export() {
        for depth_metres in [9.99, 10.0, 10.01] {
            let height = -depth_metres / ISLAND_WORLD_METRES;
            let terrain = Terrain::new(Mesh {
                vertices: vec![
                    Vec3::new(0.0, 0.0, height),
                    Vec3::new(1.0, 0.0, height),
                    Vec3::new(0.0, 1.0, height),
                ],
                normals: vec![Vec3::Z; 3],
                triangles: vec![0, 1, 2],
                ..Mesh::default()
            });
            for (appearance_id, radius_metres) in [(0, 0.1), (LARGE_BOULDER_APPEARANCE_FLAG, 2.0)] {
                let mut rock_body = body(
                    appearance_id,
                    Vec3::new(0.25, 0.25, height),
                    radius_metres / ISLAND_WORLD_METRES,
                );
                resolve_rock_terrain_contact(&terrain, &mut rock_body);
                let (rocks, stone_vertices) = terrain_supported_rocks(2018, &terrain, &[rock_body]);
                if depth_metres > 10.0 {
                    assert!(
                        rocks.is_empty(),
                        "deep rocks must not create meshes or colliders"
                    );
                    assert!(
                        stone_vertices.is_empty(),
                        "deep rocks must not affect vegetation"
                    );
                } else {
                    assert_eq!(
                        rocks.len(),
                        1,
                        "rocks at or above the cutoff must be retained"
                    );
                    assert!((rocks[0].anchor.z - height).abs() < 1.0e-7);
                    assert!(!stone_vertices.is_empty());
                }
            }
        }
    }

    #[test]
    pub(super) fn steep_terrain_contact_does_not_become_stable_support() {
        let normal = Vec3::new(
            (1.0 - ROCK_MINIMUM_SETTLED_NORMAL_Z.powi(2)).sqrt(),
            0.0,
            ROCK_MINIMUM_SETTLED_NORMAL_Z - 0.01,
        )
        .normalize();
        let terrain = Terrain::new(Mesh {
            vertices: vec![
                Vec3::new(0.0, 0.0, 0.1),
                Vec3::new(1.0, 0.0, 0.1),
                Vec3::new(0.0, 1.0, 0.1),
            ],
            normals: vec![normal; 3],
            triangles: vec![0, 1, 2],
            uv: Vec::new(),
        });
        let mut body = body(0, Vec3::new(0.25, 0.25, 0.05), 0.01);

        resolve_rock_terrain_contact(&terrain, &mut body);

        assert!(body.supported);
        assert!(!body.stable_support);
    }

    #[test]
    pub(super) fn generated_settlements_export_stones_without_clearing_vertex_cover() {
        let island = Island::generate(
            2018,
            IslandOptions {
                terrain_size: 65,
                ..IslandOptions::default()
            },
        )
        .unwrap();
        let boulders = &island.decorations().boulders;
        assert!(
            !boulders.is_empty(),
            "steep island fixture must settle large boulders"
        );
        assert!(
            boulders
                .iter()
                .all(|sphere| sphere.is_finite() && sphere.w > 0.5 / ISLAND_WORLD_METRES)
        );
        let bytes = bincode::serialize(island.decorations()).unwrap();
        let restored: Decorations = bincode::deserialize(&bytes).unwrap();
        assert_eq!(*island.decorations(), restored);
        let stones = island.decorations().stone_vertices();

        assert!(!stones.is_empty());
        assert!(
            stones
                .iter()
                .all(|&vertex| island.environment.values[vertex as usize].y > 0.99)
        );
        assert!(
            stones
                .iter()
                .any(|&vertex| island.material.values[vertex as usize].y > 0.0)
        );
    }

    #[test]
    fn cached_contacts_preserve_settling_bits_when_bodies_move_and_wake() {
        for slope in [0.0, 0.2, 1.5] {
            let normal = Vec3::new(-slope, 0.0, 1.0).normalize();
            let terrain = Terrain::new(Mesh {
                vertices: vec![
                    Vec3::new(0.0, 0.0, 0.1),
                    Vec3::new(1.0, 0.0, 0.1 + slope),
                    Vec3::new(0.0, 1.0, 0.1),
                ],
                normals: vec![normal; 3],
                triangles: vec![0, 1, 2],
                uv: Vec::new(),
            });
            // Includes a sleeping support struck by a falling body, overlapping
            // bodies that shift XY during pair contacts, and nearest-vertex fallback.
            let mut bodies = vec![
                body(0, Vec3::new(0.25, 0.25, 0.1 + slope * 0.25), 0.001),
                body(1, Vec3::new(0.2505, 0.25, 0.102 + slope * 0.25), 0.001),
                body(2, Vec3::new(0.2495, 0.2505, 0.102 + slope * 0.25), 0.001),
                body(3, Vec3::new(0.9, 0.9, 0.2), 0.0005),
            ];
            bodies[0].sleeping = true;
            bodies[1].velocity.z = -0.03;
            bodies[2].velocity = Vec3::new(0.001, -0.001, -0.01);
            bodies[3].velocity = Vec3::new(0.005, 0.001, -0.02);
            let mut reference = bodies.clone();
            simulate_without_contact_cache(&terrain, &mut reference);
            simulate_rock_bodies(&terrain, &mut bodies);
            for (actual, expected) in bodies.iter().zip(&reference) {
                assert_eq!(
                    actual.centre.to_array().map(f32::to_bits),
                    expected.centre.to_array().map(f32::to_bits)
                );
                assert_eq!(
                    actual.velocity.to_array().map(f32::to_bits),
                    expected.velocity.to_array().map(f32::to_bits)
                );
                assert_eq!(actual, expected);
            }
        }
    }

    // Keep the pre-cache solver loop as an independent ordering/sampling oracle.
    fn simulate_without_contact_cache(terrain: &Terrain, bodies: &mut [RockBody]) {
        let mut grid = RockCollisionGrid::new(bodies.len());
        for _ in 0..ROCK_SIMULATION_STEPS {
            if bodies.iter().all(|body| body.sleeping) {
                break;
            }
            for body in &mut *bodies {
                body.supported = false;
                body.stable_support = false;
                if body.sleeping {
                    body.supported = true;
                    body.stable_support = true;
                    continue;
                }
                body.velocity.z -= ROCK_GRAVITY * ROCK_SIMULATION_STEP;
                body.velocity *= 0.999_5;
                body.centre += body.velocity * ROCK_SIMULATION_STEP;
                constrain_rock_to_island(body);
                resolve_rock_terrain_contact(terrain, body);
            }
            grid.rebuild(bodies);
            resolve_rock_body_contacts(bodies, &grid);
            for body in &mut *bodies {
                resolve_rock_terrain_contact(terrain, body);
                if body.stable_support && body.velocity.length_squared() <= ROCK_SLEEP_SPEED.powi(2)
                {
                    body.quiet_steps = body.quiet_steps.saturating_add(1);
                    if body.quiet_steps >= ROCK_SLEEP_STEPS {
                        body.velocity = Vec3::ZERO;
                        body.sleeping = true;
                    }
                } else {
                    body.quiet_steps = 0;
                }
            }
        }
    }

    fn resolve_rock_terrain_contact(terrain: &Terrain, body: &mut RockBody) {
        let (height, normal) = terrain.sample_surface(body.centre.x, body.centre.y);
        resolve_rock_surface_contact(body, height, normal);
    }

    pub(super) fn body(appearance_id: u32, centre: Vec3, radius: f32) -> RockBody {
        RockBody {
            centre,
            velocity: Vec3::ZERO,
            radius,
            appearance_id,
            supported: false,
            stable_support: false,
            quiet_steps: 0,
            sleeping: false,
        }
    }
}
