//! Owned spatial index over the displayed terrain; the generator retains its
//! topology. Traversals borrow that topology and allocate no per-query buffers.
use crate::{Scene, command::BedView, surface};
use bevy::prelude::*;
use planet_rs::{DVec3, PlanetTerrain};
use std::sync::Arc;

pub(super) struct Ground {
    points: Arc<Vec<DVec3>>,
    faces: Arc<Vec<usize>>,
    nodes: Arc<Vec<Node>>,
    pub outer_radius: f32,
    rocks: Vec<RockCollider>,
    logs: Vec<LogCollider>,
}

#[derive(Clone, Copy, Debug)]
pub struct RockCollider {
    pub centre: Vec3,
    pub radius: f32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct LogCollider {
    pub a: Vec3,
    pub b: Vec3,
    pub radius: f32,
}
impl LogCollider {
    fn hit(self, origin: Vec3, direction: Vec3, limit: f32) -> Option<f32> {
        let axis = self.b - self.a;
        let offset = origin - self.a;
        let length = axis.length_squared();
        let along = axis.dot(direction);
        let start = axis.dot(offset);
        let first = length - along * along;
        let second = length * offset.dot(direction) - start * along;
        let third = length * (offset.length_squared() - self.radius * self.radius) - start * start;
        let discriminant = second * second - first * third;
        let body = if first > 1e-16 && discriminant >= 0.0 {
            let hit = (-second - discriminant.sqrt()) / first;
            let station = start + hit * along;
            (hit >= 0.0 && hit <= limit && station > 0.0 && station < length).then_some(hit)
        } else {
            None
        };
        [self.a, self.b]
            .into_iter()
            .filter_map(|centre| {
                let offset = origin - centre;
                let projection = offset.dot(direction);
                let discriminant =
                    projection * projection - offset.length_squared() + self.radius * self.radius;
                if discriminant < 0.0 {
                    return None;
                }
                let hit = -projection - discriminant.sqrt();
                (hit >= 0.0 && hit <= limit).then_some(hit)
            })
            .chain(body)
            .min_by(f32::total_cmp)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct SurfaceSample {
    pub point: Vec3,
    pub normal: Vec3,
    pub material: [f32; 4],
    pub submerged: bool,
}

struct Node {
    min: Vec3,
    max: Vec3,
    contents: Contents,
}

enum Contents {
    Leaf { start: usize, end: usize },
    Branch { left: usize, right: usize },
}

impl Ground {
    /// Terrain-only root, slope and interpolated material for radial vegetation.
    pub(crate) fn forest_sample(
        &self,
        terrain: &PlanetTerrain,
        up: Vec3,
        original: bool,
    ) -> Option<(Vec3, Vec3, [f32; 4])> {
        let sample = self.surface_sample(terrain, up, original)?;
        (original || !sample.submerged).then_some((sample.point, sample.normal, sample.material))
    }

    pub(crate) fn surface_sample(
        &self,
        terrain: &PlanetTerrain,
        up: Vec3,
        original: bool,
    ) -> Option<SurfaceSample> {
        let origin = up * self.outer_radius;
        let (distance, face) = self.intersect(terrain, 0, origin, -up, self.outer_radius)?;
        let point = origin - up * distance;
        let ids = terrain.topology.triangles[face].map(|i| i as usize);
        let [anchor, second, third] = ids.map(|i| self.points[i]);
        let normal = (second - anchor).cross(third - anchor);
        let area = normal.length_squared();
        if area <= 1.0e-28 {
            return None;
        }
        let delta = DVec3::from_array(point.to_array().map(f64::from)) - anchor;
        let weight_b = delta.cross(third - anchor).dot(normal) / area;
        let weight_c = (second - anchor).cross(delta).dot(normal) / area;
        #[allow(clippy::cast_possible_truncation)]
        let weights = [1.0 - weight_b - weight_c, weight_b, weight_c].map(|x| x as f32);
        let submerged =
            inland_water_hit(terrain, face, origin, -up).is_some_and(|hit| hit <= distance);
        let materials = ids.map(|i| surface::terrain_material(terrain, i, original));
        let material =
            std::array::from_fn(|channel| (0..3).map(|i| materials[i][channel] * weights[i]).sum());
        Some(SurfaceSample {
            point,
            normal: surface::vector(normal.normalize()),
            material,
            submerged,
        })
    }

    pub fn new(scene: &Scene) -> Self {
        let points: Vec<_> = (0..scene.terrain.elevations.len())
            .map(|i| surface::displayed_position(&scene.terrain, i, scene.bed == BedView::Original))
            .collect();
        let outer_radius = points
            .iter()
            .map(|p| surface::vector(*p).length())
            .fold(1.0, f32::max)
            + 0.01;
        let mut ground = Self {
            points: Arc::new(points),
            faces: Arc::new((0..scene.terrain.topology.triangles.len()).collect()),
            nodes: Arc::default(),
            outer_radius,
            rocks: Vec::new(),
            logs: Vec::new(),
        };
        ground.build(&scene.terrain, 0, ground.faces.len());
        ground
    }

    fn build(&mut self, terrain: &PlanetTerrain, start: usize, end: usize) -> usize {
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        for &face in &self.faces[start..end] {
            for i in terrain.topology.triangles[face] {
                let point = surface::vector(self.points[i as usize]);
                min = min.min(point);
                max = max.max(point);
            }
        }
        let node = self.nodes.len();
        Arc::get_mut(&mut self.nodes)
            .expect("exclusive index construction")
            .push(Node {
                min: min - Vec3::splat(1.0e-6),
                max: max + Vec3::splat(1.0e-6),
                contents: Contents::Leaf { start, end },
            });
        if end - start > 16 {
            let size = max - min;
            let axis = if size.x >= size.y && size.x >= size.z {
                0
            } else if size.y >= size.z {
                1
            } else {
                2
            };
            let middle = start + (end - start) / 2;
            let center = |face: usize| {
                terrain.topology.triangles[face]
                    .iter()
                    .map(|&i| self.points[i as usize][axis])
                    .sum::<f64>()
            };
            Arc::get_mut(&mut self.faces).expect("exclusive index construction")[start..end]
                .select_nth_unstable_by(middle - start, |&a, &b| {
                    center(a).total_cmp(&center(b)).then(a.cmp(&b))
                });
            let left = self.build(terrain, start, middle);
            let right = self.build(terrain, middle, end);
            Arc::get_mut(&mut self.nodes).expect("exclusive index construction")[node].contents =
                Contents::Branch { left, right };
        }
        node
    }

    pub fn hit(
        &self,
        terrain: &PlanetTerrain,
        origin: Vec3,
        direction: Vec3,
        limit: f32,
    ) -> Option<Vec3> {
        let terrain_hit = self
            .intersect(terrain, 0, origin, direction, limit)
            .map(|(distance, _)| distance);
        let distance = self
            .rocks
            .iter()
            .filter_map(|rock| {
                let delta = origin - rock.centre;
                let b = delta.dot(direction);
                let discriminant = b * b - (delta.length_squared() - rock.radius * rock.radius);
                if discriminant < 0.0 {
                    return None;
                }
                let hit = -b - discriminant.sqrt();
                (hit >= 0.0 && hit <= limit).then_some(hit)
            })
            .chain(
                self.logs
                    .iter()
                    .filter_map(|log| log.hit(origin, direction, limit)),
            )
            .chain(terrain_hit)
            .min_by(f32::total_cmp)?;
        Some(origin + direction * distance)
    }

    /// Share the immutable BVH with detail workers. Decorative rock contacts
    /// remain owned by the explorer and are never part of terrain snapshots.
    pub fn terrain_query(&self) -> Self {
        Self {
            points: Arc::clone(&self.points),
            faces: Arc::clone(&self.faces),
            nodes: Arc::clone(&self.nodes),
            outer_radius: self.outer_radius,
            rocks: Vec::new(),
            logs: Vec::new(),
        }
    }

    pub(crate) fn set_logs(&mut self, logs: Vec<LogCollider>) {
        self.logs = logs;
    }

    pub fn set_rocks(&mut self, rocks: Vec<RockCollider>) {
        self.rocks = rocks;
    }

    /// Tests resident rock/log contacts against a placement and its approach.
    pub(crate) fn placement_obstructed(
        &self,
        root: &GlobalTransform,
        size: Vec2,
        height: f32,
    ) -> bool {
        let inverse = root.affine().matrix3.inverse();
        let local = |point| inverse * (point - root.translation());
        let scale = inverse.x_axis.length();
        let min = Vec3::new(-size.x * 0.5, -0.03, -size.y * 0.5);
        let max = Vec3::new(size.x * 0.5, height, size.y * 0.5);
        self.rocks.iter().any(|rock| {
            let point = local(rock.centre);
            point.distance_squared(point.clamp(min, max)) < (rock.radius * scale).powi(2)
        }) || self.logs.iter().any(|log| {
            let a = local(log.a);
            let b = local(log.b);
            let padding = Vec3::splat(log.radius * scale);
            bounds_hit(min - padding, max + padding, a, b - a, 1.0)
        })
    }

    pub fn nearby_faces(&self, terrain: &PlanetTerrain, centre: Vec3, radius: f32) -> Vec<usize> {
        fn visit(
            ground: &Ground,
            terrain: &PlanetTerrain,
            node: usize,
            centre: Vec3,
            squared: f32,
            out: &mut Vec<usize>,
        ) {
            let node = &ground.nodes[node];
            if centre.distance_squared(centre.clamp(node.min, node.max)) > squared {
                return;
            }
            match node.contents {
                Contents::Leaf { start, end } => {
                    for &face in &ground.faces[start..end] {
                        let points = terrain.topology.triangles[face]
                            .map(|i| surface::vector(ground.points[i as usize]));
                        let low = points[0].min(points[1]).min(points[2]);
                        let high = points[0].max(points[1]).max(points[2]);
                        if centre.distance_squared(centre.clamp(low, high)) <= squared {
                            out.push(face);
                        }
                    }
                }
                Contents::Branch { left, right } => {
                    visit(ground, terrain, left, centre, squared, out);
                    visit(ground, terrain, right, centre, squared, out);
                }
            }
        }
        let mut faces = Vec::new();
        visit(self, terrain, 0, centre, radius * radius, &mut faces);
        faces.sort_unstable();
        faces
    }

    pub fn radius(&self, terrain: &PlanetTerrain, direction: Vec3) -> Option<f32> {
        self.hit(
            terrain,
            direction * self.outer_radius,
            -direction,
            self.outer_radius,
        )
        .map(|point| point.dot(direction))
    }

    /// Final terrain and clipped inland water radii, excluding decorative rocks.
    pub fn water_support(
        &self,
        terrain: &PlanetTerrain,
        direction: Vec3,
    ) -> Option<(f32, Option<f32>)> {
        let origin = direction * self.outer_radius;
        let ray = -direction;
        let (distance, face) = self.intersect(terrain, 0, origin, ray, self.outer_radius)?;
        let water = inland_water_hit(terrain, face, origin, ray)
            .map(|distance| (origin + ray * distance).dot(direction));
        Some(((origin + ray * distance).dot(direction), water))
    }

    fn intersect(
        &self,
        terrain: &PlanetTerrain,
        node: usize,
        origin: Vec3,
        direction: Vec3,
        mut limit: f32,
    ) -> Option<(f32, usize)> {
        let node = &self.nodes[node];
        if !bounds_hit(node.min, node.max, origin, direction, limit) {
            return None;
        }
        match node.contents {
            Contents::Leaf { start, end } => {
                let mut hit = None;
                for &face in &self.faces[start..end] {
                    let points = terrain.topology.triangles[face].map(|i| self.points[i as usize]);
                    if let Some(distance) = triangle_hit(points, origin, direction)
                        && distance < limit
                    {
                        limit = distance;
                        hit = Some((distance, face));
                    }
                }
                hit
            }
            Contents::Branch { left, right } => {
                let first = self.intersect(terrain, left, origin, direction, limit);
                let second = self.intersect(
                    terrain,
                    right,
                    origin,
                    direction,
                    first.map_or(limit, |(distance, _)| distance),
                );
                second.or(first)
            }
        }
    }
}

fn inland_water_hit(terrain: &PlanetTerrain, face: usize, origin: Vec3, ray: Vec3) -> Option<f32> {
    let surface = &terrain.river_surface;
    // Water triangles are emitted in supporting terrain-face order.
    let start = surface.terrain_faces.partition_point(|&id| id < face);
    let end = surface.terrain_faces.partition_point(|&id| id <= face);
    surface.triangles[start..end]
        .iter()
        .filter_map(|triangle| {
            triangle_hit(triangle.map(|i| surface.positions[i as usize]), origin, ray)
        })
        .min_by(f32::total_cmp)
}

fn bounds_hit(min: Vec3, max: Vec3, origin: Vec3, direction: Vec3, mut far: f32) -> bool {
    let mut near: f32 = 0.0;
    for axis in 0..3 {
        if direction[axis].abs() < 1.0e-12 {
            if origin[axis] < min[axis] || origin[axis] > max[axis] {
                return false;
            }
        } else {
            let a = (min[axis] - origin[axis]) / direction[axis];
            let b = (max[axis] - origin[axis]) / direction[axis];
            near = near.max(a.min(b));
            far = far.min(a.max(b));
            if near > far {
                return false;
            }
        }
    }
    true
}

#[allow(clippy::cast_possible_truncation)]
fn triangle_hit([a, b, c]: [DVec3; 3], origin: Vec3, direction: Vec3) -> Option<f32> {
    // Double precision matters for the tiny, skinny coastal faces. Pick and
    // collision must agree on shared edges, including hits on a triangle vertex.
    let origin = DVec3::from_array(origin.to_array().map(f64::from));
    let direction = DVec3::from_array(direction.to_array().map(f64::from));
    let ab = b - a;
    let ac = c - a;
    let cross = direction.cross(ac);
    let determinant = ab.dot(cross);
    if determinant.abs() < 1.0e-24 {
        return None;
    }
    let offset = origin - a;
    let barycentric_b = offset.dot(cross) / determinant;
    let barycentric_c = direction.dot(offset.cross(ab)) / determinant;
    let distance = ac.dot(offset.cross(ab)) / determinant;
    (barycentric_b >= -1.0e-8
        && barycentric_c >= -1.0e-8
        && barycentric_b + barycentric_c <= 1.0 + 1.0e-8
        && distance >= 0.0)
        .then_some(distance as f32)
}

#[cfg(test)]
pub(super) fn test_scene() -> Scene {
    use crate::command::{GenerationMode, RiverDisplay};
    use planet_rs::{PlanetOptions, TerrainOptions, generate_terrain};
    Scene {
        terrain: generate_terrain(
            PlanetOptions {
                vertex_count: 256,
                ..PlanetOptions::default()
            },
            TerrainOptions {
                relief: 0.0,
                hydraulic_passes: 0,
                thermal_passes: 0,
                refinement_passes: 1,
                river_refinement_passes: 0,
                river_depth: 0.0,
                connect_seas: false,
                ..TerrainOptions::default()
            },
        )
        .unwrap()
        .into(),
        seed: 42,
        generation: GenerationMode::Terrain,
        bed: BedView::Carved,
        river_display: RiverDisplay::Show,
        no_ocean: true,
        wireframe: false,
        smooth: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vegetation_checks_clipped_water_even_on_a_partially_covered_face() {
        let mut scene = test_scene();
        let terrain = std::sync::Arc::get_mut(&mut scene.terrain).unwrap();
        let points = terrain.topology.triangles[0]
            .map(|i| surface::displayed_position(terrain, i as usize, false));
        let centre = (points[0] + points[1] + points[2]) / 3.0;
        let wet = surface::vector(centre.normalize());
        let dry = surface::vector(centre.lerp(points[0], 0.8).normalize());
        // The interpolated field alone would reject the entire triangle.
        for (water, &height) in terrain.water_elevations.iter_mut().zip(&terrain.elevations) {
            *water = height + 0.00003;
        }
        terrain.river_surface.positions = points.map(|p| centre.lerp(p, 0.2) * 1.00003).into();
        terrain.river_surface.triangles = vec![[0, 1, 2]];
        terrain.river_surface.terrain_faces = vec![0];
        terrain.river_surface.standing_faces = vec![true];
        let ground = Ground::new(&scene);
        assert!(ground.forest_sample(&scene.terrain, dry, false).is_some());
        assert!(ground.forest_sample(&scene.terrain, wet, false).is_none());
        assert!(ground.forest_sample(&scene.terrain, wet, true).is_some());
    }

    #[test]
    fn fallen_log_capsule_supports_the_shaft_and_ends_with_radial_gravity() {
        for up in [Vec3::X, -Vec3::Y, Vec3::Z] {
            let axis = up.any_orthonormal_vector();
            let log = LogCollider {
                a: axis * -2.0,
                b: axis * 2.0,
                radius: 0.3,
            };
            let hit = log.hit(up * 2.0, -up, 4.0).unwrap();
            assert!((hit - 1.7).abs() < 1e-5);
            assert!(log.hit(up * 2.0 + axis * 2.2, -up, 4.0).is_some());
            assert!(log.hit(up * 2.0 + axis * 2.5, -up, 4.0).is_none());
            assert!(log.hit(axis * 4.0, -axis, 6.0).is_some());
        }
    }

    #[test]
    fn detail_workers_share_the_index_and_retain_their_terrain_generation() {
        let mut scene = test_scene();
        let mut ground = Ground::new(&scene);
        let query = ground.terrain_query();
        assert!(Arc::ptr_eq(&ground.points, &query.points));
        assert!(Arc::ptr_eq(&ground.faces, &query.faces));
        assert!(Arc::ptr_eq(&ground.nodes, &query.nodes));
        let up = Vec3::Y;
        let floor = query.radius(&scene.terrain, up).unwrap();
        ground.set_rocks(vec![RockCollider {
            centre: up * (floor + 0.003),
            radius: 0.001,
        }]);
        assert!(ground.radius(&scene.terrain, up).unwrap() > floor + 0.002);
        assert_eq!(query.radius(&scene.terrain, up), Some(floor));

        // A regeneration can be published while a worker still reads the old
        // terrain. The worker owns only Arc handles and its local snapshot.
        let terrain = Arc::clone(&scene.terrain);
        let mut next = test_scene().terrain;
        for elevation in &mut Arc::get_mut(&mut next).unwrap().elevations {
            *elevation += 0.03;
        }
        scene.terrain = next;
        let worker = std::thread::spawn(move || {
            let faces = query.nearby_faces(&terrain, up, 0.3);
            assert!(!faces.is_empty());
            query.radius(&terrain, up).unwrap()
        });
        assert!((worker.join().unwrap() - floor).abs() < 1.0e-6);
        let updated = Ground::new(&scene).radius(&scene.terrain, up).unwrap();
        assert!((updated - floor * 1.03).abs() < 1.0e-6);
    }

    #[test]
    fn water_support_samples_clipped_render_geometry_and_ignores_rocks() {
        let mut scene = test_scene();
        let points = scene.terrain.topology.triangles[0]
            .map(|i| surface::displayed_position(&scene.terrain, i as usize, false));
        let middle = (points[0] + points[1] + points[2]) / 3.0;
        let terrain = Arc::get_mut(&mut scene.terrain).unwrap();
        terrain.river_surface.positions = points.map(|p| middle.lerp(p, 0.2) * 1.003).into();
        terrain.river_surface.triangles = vec![[0, 1, 2]];
        terrain.river_surface.terrain_faces = vec![0];
        let mut ground = Ground::new(&scene);
        let up = surface::vector(middle.normalize());
        let (floor, water) = ground.water_support(&scene.terrain, up).unwrap();
        assert!((water.unwrap() - floor * 1.003).abs() < 1.0e-6);
        let outside = surface::vector(middle.lerp(points[0], 0.8).normalize());
        assert!(
            ground
                .water_support(&scene.terrain, outside)
                .unwrap()
                .1
                .is_none()
        );
        ground.set_rocks(vec![RockCollider {
            centre: up * (floor + 0.003),
            radius: 0.001,
        }]);
        assert!(ground.radius(&scene.terrain, up).unwrap() > floor + 0.002);
        assert_eq!(
            ground.water_support(&scene.terrain, up),
            Some((floor, water))
        );
    }

    #[test]
    fn boulders_support_radial_queries_and_clearing_restores_terrain() {
        let scene = test_scene();
        let mut ground = Ground::new(&scene);
        for up in [Vec3::Y, -Vec3::Y] {
            let floor = ground.radius(&scene.terrain, up).unwrap();
            ground.set_rocks(vec![RockCollider {
                centre: up * floor,
                radius: 0.003,
            }]);
            let supported = ground.radius(&scene.terrain, up).unwrap();
            assert!((supported - floor - 0.003).abs() < 0.0001);
            ground.set_rocks(Vec::new());
            assert!((ground.radius(&scene.terrain, up).unwrap() - floor).abs() < 1.0e-6);
        }
    }

    #[test]
    fn spatial_queries_match_all_triangles_including_both_poles_and_misses() {
        let scene = test_scene();
        let ground = Ground::new(&scene);
        let mut directions = vec![Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y, Vec3::Z, -Vec3::Z];
        directions.extend(
            scene
                .terrain
                .topology
                .directions
                .iter()
                .take(100)
                .map(|&p| surface::vector(p)),
        );
        for direction in directions {
            let origin = direction * 3.0;
            let expected = scene
                .terrain
                .topology
                .triangles
                .iter()
                .filter_map(|face| {
                    triangle_hit(face.map(|i| ground.points[i as usize]), origin, -direction)
                })
                .min_by(f32::total_cmp)
                .unwrap();
            let hit = ground
                .hit(&scene.terrain, origin, -direction, 50.0)
                .unwrap();
            assert!((hit.distance(origin) - expected).abs() < 1.0e-5);
            assert!(
                (hit.length() - ground.radius(&scene.terrain, direction).unwrap()).abs() < 1.0e-5
            );
        }
        assert!(
            ground
                .hit(&scene.terrain, Vec3::Z * 3.0, Vec3::X, 50.0)
                .is_none()
        );
        assert!(
            ground
                .hit(&scene.terrain, Vec3::Z * 3.0, -Vec3::Z, 0.1)
                .is_none()
        );
    }
}
