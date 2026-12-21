#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

use std::collections::HashMap;

use crate::{
    BoundingBox, Mesh, Vec2, Vec3,
    mesh::{
        CLAMP_BOTTOM, CLAMP_LEFT, CLAMP_RIGHT, CLAMP_TOP, clamp_grid_boundaries, is_tile_corner,
        tile_cut,
    },
};

const TRANSITION_FRACTION: f32 = 0.12;
const TRIANGLE_AREA_EPSILON: f32 = 1.0e-20;

pub(crate) struct MeshClipper<'a> {
    mesh: &'a Mesh,
}

#[derive(Clone, Copy, Debug, Default)]
struct ClipVertex {
    position: Vec3,
    normal: Vec3,
    uv: Vec2,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct ClipVertexKey([u32; 8]);

struct MeshSampler<'a> {
    mesh: &'a Mesh,
    dimension: usize,
    offsets: Vec<usize>,
    faces: Vec<u32>,
}

impl From<ClipVertex> for ClipVertexKey {
    fn from(vertex: ClipVertex) -> Self {
        Self([
            vertex.position.x.to_bits(),
            vertex.position.y.to_bits(),
            vertex.position.z.to_bits(),
            vertex.normal.x.to_bits(),
            vertex.normal.y.to_bits(),
            vertex.normal.z.to_bits(),
            vertex.uv.x.to_bits(),
            vertex.uv.y.to_bits(),
        ])
    }
}

impl<'a> MeshClipper<'a> {
    pub(crate) const fn new(mesh: &'a Mesh) -> Self {
        Self { mesh }
    }

    #[must_use]
    pub(crate) fn sliced(
        &self,
        bounds: BoundingBox,
        coarser: Option<&Mesh>,
        clamp_sides: u8,
    ) -> Mesh {
        self.sliced_grid(bounds, 1, coarser, clamp_sides)
            .pop()
            .unwrap_or_default()
    }

    #[must_use]
    pub(crate) fn sliced_grid(
        &self,
        bounds: BoundingBox,
        divisions: usize,
        coarser: Option<&Mesh>,
        clamp_sides: u8,
    ) -> Vec<Mesh> {
        if divisions == 0 {
            return Vec::new();
        }
        let width = bounds.max.x - bounds.min.x;
        let height = bounds.max.y - bounds.min.y;
        if width <= 0.0 || height <= 0.0 {
            return vec![Mesh::default(); divisions * divisions];
        }

        let mut output = vec![Mesh::default(); divisions * divisions];
        let mut remaps: Vec<HashMap<ClipVertexKey, u32>> =
            (0..output.len()).map(|_| HashMap::new()).collect();
        let coordinate = |value: f32, minimum: f32, span: f32| {
            (((value - minimum) / span * divisions as f32).floor() as usize).min(divisions - 1)
        };

        for triangle in self.mesh.triangles.chunks_exact(3) {
            let indices = [
                triangle[0] as usize,
                triangle[1] as usize,
                triangle[2] as usize,
            ];
            if !triangle_touches_bounds(indices.map(|index| self.mesh.vertices[index]), bounds) {
                continue;
            }
            let source = indices.map(|index| {
                let position = self.mesh.vertices[index];
                ClipVertex {
                    position,
                    normal: self.mesh.normals[index],
                    uv: self
                        .mesh
                        .uv
                        .get(index)
                        .copied()
                        .unwrap_or(position.truncate()),
                }
            });
            let minimum_x = source
                .iter()
                .map(|vertex| vertex.position.x)
                .fold(f32::MAX, f32::min);
            let maximum_x = source
                .iter()
                .map(|vertex| vertex.position.x)
                .fold(f32::MIN, f32::max);
            let minimum_y = source
                .iter()
                .map(|vertex| vertex.position.y)
                .fold(f32::MAX, f32::min);
            let maximum_y = source
                .iter()
                .map(|vertex| vertex.position.y)
                .fold(f32::MIN, f32::max);
            if maximum_x < bounds.min.x
                || minimum_x > bounds.max.x
                || maximum_y < bounds.min.y
                || minimum_y > bounds.max.y
            {
                continue;
            }
            let start_x = coordinate(minimum_x.max(bounds.min.x), bounds.min.x, width);
            let end_x = coordinate(maximum_x.min(bounds.max.x), bounds.min.x, width);
            let start_y = coordinate(minimum_y.max(bounds.min.y), bounds.min.y, height);
            let end_y = coordinate(maximum_y.min(bounds.max.y), bounds.min.y, height);
            for y in start_y..=end_y {
                for x in start_x..=end_x {
                    let tile = y * divisions + x;
                    let tile_bounds = BoundingBox::new(
                        Vec3::new(
                            bounds.min.x + width * x as f32 / divisions as f32,
                            bounds.min.y + height * y as f32 / divisions as f32,
                            bounds.min.z,
                        ),
                        Vec3::new(
                            bounds.min.x + width * (x + 1) as f32 / divisions as f32,
                            bounds.min.y + height * (y + 1) as f32 / divisions as f32,
                            bounds.max.z,
                        ),
                    );
                    append_clipped_triangle(
                        source,
                        tile_bounds,
                        &mut output[tile],
                        &mut remaps[tile],
                    );
                }
            }
        }
        if let Some(coarser) = coarser.filter(|_| clamp_sides != 0) {
            // Morph the clipped vertices, not the source triangle. A source
            // triangle can span several groups with different side masks;
            // morphing it first gives their shared cut different heights.
            morph_clipped_tiles(
                &mut output,
                coarser,
                bounds,
                clamp_sides,
                transition_width(self.mesh, bounds),
            );
            let coarse_patch = coarser.sliced(bounds);
            clamp_grid_boundaries(&mut output, &coarse_patch, bounds, clamp_sides);
        }
        output
    }
}

fn morph_clipped_tiles(
    tiles: &mut [Mesh],
    coarser: &Mesh,
    bounds: BoundingBox,
    clamp_sides: u8,
    transition_width: f32,
) {
    let coarse_sampler = MeshSampler::new(coarser);
    for tile in tiles {
        for (position, normal) in tile.vertices.iter_mut().zip(&mut tile.normals) {
            let distance = clamp_distance(*position, bounds, clamp_sides);
            if distance >= transition_width {
                continue;
            }
            let detail_weight = smoothstep((distance / transition_width).clamp(0.0, 1.0));
            let Some((coarse_height, coarse_normal)) = coarse_sampler.sample(position.truncate())
            else {
                continue;
            };
            position.z = (position.z - coarse_height).mul_add(detail_weight, coarse_height);
            *normal = coarse_normal
                .lerp(*normal, detail_weight)
                .normalize_or_zero();
        }
    }
}

fn transition_width(mesh: &Mesh, bounds: BoundingBox) -> f32 {
    let extent = (bounds.max.x - bounds.min.x)
        .abs()
        .min((bounds.max.y - bounds.min.y).abs());
    let (total, count) =
        mesh.triangles
            .chunks_exact(3)
            .take(4096)
            .fold((0.0, 0_u32), |(total, count), triangle| {
                let a = mesh.vertices[triangle[0] as usize];
                let b = mesh.vertices[triangle[1] as usize];
                (total + a.distance(b), count + 1)
            });
    let mean_edge = total / count.max(1) as f32;
    (mean_edge * 4.0)
        .max(extent * TRANSITION_FRACTION)
        .min(extent * 0.3)
}

fn clamp_distance(position: Vec3, bounds: BoundingBox, sides: u8) -> f32 {
    let mut distance = f32::INFINITY;
    if sides & CLAMP_TOP != 0 {
        distance = distance.min((bounds.max.y - position.y).max(0.0));
    }
    if sides & CLAMP_LEFT != 0 {
        distance = distance.min((position.x - bounds.min.x).max(0.0));
    }
    if sides & CLAMP_BOTTOM != 0 {
        distance = distance.min((position.y - bounds.min.y).max(0.0));
    }
    if sides & CLAMP_RIGHT != 0 {
        distance = distance.min((bounds.max.x - position.x).max(0.0));
    }
    distance
}

fn append_clipped_triangle(
    source: [ClipVertex; 3],
    tile_bounds: BoundingBox,
    output: &mut Mesh,
    remap: &mut HashMap<ClipVertexKey, u32>,
) {
    let mut first = [ClipVertex::default(); 8];
    first[..3].copy_from_slice(&source);
    let mut second = [ClipVertex::default(); 8];
    let mut length = clip_polygon(&first[..3], &mut second, 0, tile_bounds.min.x, true);
    length = clip_polygon(&second[..length], &mut first, 0, tile_bounds.max.x, false);
    length = clip_polygon(&first[..length], &mut second, 1, tile_bounds.min.y, true);
    length = clip_polygon(&second[..length], &mut first, 1, tile_bounds.max.y, false);
    if length < 3 {
        return;
    }

    let mut mapped = [0_u32; 8];
    for (index, vertex) in first[..length].iter().copied().enumerate() {
        // Preserve the original samples and shared edge cuts verbatim. Only
        // a corner introduced by two clip planes needs face reprojection.
        let vertex = if is_tile_corner(vertex.position, tile_bounds)
            && !source.iter().any(|v| v.position == vertex.position)
        {
            reproject_clip_vertex(vertex, source)
        } else {
            vertex
        };
        let key = ClipVertexKey::from(vertex);
        mapped[index] = *remap.entry(key).or_insert_with(|| {
            let mapped = output.vertices.len() as u32;
            output.vertices.push(vertex.position);
            output.normals.push(vertex.normal);
            output.uv.push(vertex.uv);
            mapped
        });
    }
    for index in 1..length - 1 {
        let triangle = [mapped[0], mapped[index], mapped[index + 1]];
        if triangle[0] == triangle[1] || triangle[1] == triangle[2] || triangle[2] == triangle[0] {
            continue;
        }
        let [a, b, c] = triangle.map(|vertex| output.vertices[vertex as usize]);
        if (b - a).cross(c - a).length_squared() > TRIANGLE_AREA_EPSILON {
            output.triangles.extend(triangle);
        }
    }
}

fn reproject_clip_vertex(mut vertex: ClipVertex, source: [ClipVertex; 3]) -> ClipVertex {
    let positions = source.map(|source| source.position.truncate());
    let Some(weights) = barycentric(vertex.position.truncate(), positions) else {
        return canonicalize_clip_vertex(vertex);
    };
    vertex.position.z = source
        .iter()
        .zip(weights)
        .map(|(source, weight)| source.position.z * weight)
        .sum();
    vertex.normal = (source[0].normal * weights[0]
        + source[1].normal * weights[1]
        + source[2].normal * weights[2])
        .normalize_or_zero();
    vertex.uv = source
        .iter()
        .zip(weights)
        .map(|(source, weight)| source.uv * weight)
        .sum();
    canonicalize_clip_vertex(vertex)
}

fn clip_polygon(
    input: &[ClipVertex],
    output: &mut [ClipVertex; 8],
    axis: usize,
    boundary: f32,
    keep_greater: bool,
) -> usize {
    if input.is_empty() {
        return 0;
    }
    let component = |vertex: ClipVertex| {
        if axis == 0 {
            vertex.position.x
        } else {
            vertex.position.y
        }
    };
    let inside = |vertex: ClipVertex| {
        if keep_greater {
            component(vertex) >= boundary
        } else {
            component(vertex) <= boundary
        }
    };
    let mut length = 0;
    let mut previous = input[input.len() - 1];
    let mut previous_inside = inside(previous);
    for &current in input {
        let current_inside = inside(current);
        if current_inside != previous_inside {
            let denominator = component(current) - component(previous);
            if denominator.abs() > f32::EPSILON {
                let intersection = interpolate_clip_vertex(previous, current, axis, boundary);
                push_clip_vertex(output, &mut length, intersection);
            }
        }
        if current_inside {
            push_clip_vertex(output, &mut length, current);
        }
        previous = current;
        previous_inside = current_inside;
    }
    length
}

fn interpolate_clip_vertex(a: ClipVertex, b: ClipVertex, axis: usize, boundary: f32) -> ClipVertex {
    let (a, b) = if a.position[axis] < b.position[axis] {
        (a, b)
    } else {
        (b, a)
    };
    let t = (boundary - a.position[axis]) / (b.position[axis] - a.position[axis]);
    if t <= 0.0 {
        return a;
    }
    if t >= 1.0 {
        return b;
    }
    let position = tile_cut(a.position, b.position, axis, boundary);
    let uv = if a.uv == a.position.truncate() && b.uv == b.position.truncate() {
        position.truncate()
    } else {
        a.uv.lerp(b.uv, t)
    };
    ClipVertex {
        position,
        normal: a.normal.lerp(b.normal, t).normalize_or_zero(),
        uv,
    }
}

fn canonicalize_clip_vertex(mut vertex: ClipVertex) -> ClipVertex {
    let canonical = |value: f32| (value * 10_000_000.0).round() / 10_000_000.0;
    // The outer profile is shared verbatim by all terrain LODs. Rounding
    // its along-edge coordinate changes which normal a coarse profile samples,
    // particularly beside close shoreline intersections.
    if !on_domain_edge(vertex.position) {
        vertex.position = vertex.position.map(canonical);
        vertex.uv = vertex.uv.map(canonical);
    }
    vertex.normal = vertex.normal.map(canonical).normalize_or_zero();
    vertex
}

fn on_domain_edge(position: Vec3) -> bool {
    position.x <= 0.0 || position.x >= 1.0 || position.y <= 0.0 || position.y >= 1.0
}

fn push_clip_vertex(output: &mut [ClipVertex; 8], length: &mut usize, vertex: ClipVertex) {
    let distinct = *length == 0 || {
        let previous = output[*length - 1].position;
        if on_domain_edge(previous) && on_domain_edge(vertex.position) {
            previous != vertex.position
        } else {
            previous.distance_squared(vertex.position) > f32::EPSILON.powi(2)
        }
    };
    if distinct {
        output[*length] = vertex;
        *length += 1;
    }
}

impl<'a> MeshSampler<'a> {
    fn new(mesh: &'a Mesh) -> Self {
        let face_count = mesh.triangles.len() / 3;
        let dimension = ((face_count as f32 / 8.0).sqrt().ceil() as usize).clamp(8, 2048);
        let bin_count = dimension * dimension;
        let mut counts = vec![0_usize; bin_count];
        for triangle in mesh.triangles.chunks_exact(3) {
            let [minimum_x, maximum_x, minimum_y, maximum_y] =
                triangle_bin_bounds(mesh, triangle, dimension);
            for y in minimum_y..=maximum_y {
                for x in minimum_x..=maximum_x {
                    counts[y * dimension + x] += 1;
                }
            }
        }
        let mut offsets = Vec::with_capacity(bin_count + 1);
        offsets.push(0);
        for count in counts {
            offsets.push(offsets.last().copied().unwrap_or_default() + count);
        }
        let mut cursor = offsets[..bin_count].to_vec();
        let mut faces = vec![0_u32; *offsets.last().unwrap_or(&0)];
        for (face, triangle) in mesh.triangles.chunks_exact(3).enumerate() {
            let [minimum_x, maximum_x, minimum_y, maximum_y] =
                triangle_bin_bounds(mesh, triangle, dimension);
            for y in minimum_y..=maximum_y {
                for x in minimum_x..=maximum_x {
                    let bin = y * dimension + x;
                    faces[cursor[bin]] = face as u32;
                    cursor[bin] += 1;
                }
            }
        }
        Self {
            mesh,
            dimension,
            offsets,
            faces,
        }
    }

    fn sample(&self, point: Vec2) -> Option<(f32, Vec3)> {
        let x = bin_coordinate(point.x, self.dimension);
        let y = bin_coordinate(point.y, self.dimension);
        let bin = y * self.dimension + x;
        self.faces[self.offsets[bin]..self.offsets[bin + 1]]
            .iter()
            .find_map(|&face| self.sample_face(face as usize, point))
    }

    fn sample_face(&self, face: usize, point: Vec2) -> Option<(f32, Vec3)> {
        let offset = face * 3;
        let triangle = &self.mesh.triangles[offset..offset + 3];
        let indices = [
            triangle[0] as usize,
            triangle[1] as usize,
            triangle[2] as usize,
        ];
        let positions = indices.map(|index| self.mesh.vertices[index]);
        barycentric(point, positions.map(Vec3::truncate)).map(|weights| {
            let height = positions[0].z * weights[0]
                + positions[1].z * weights[1]
                + positions[2].z * weights[2];
            let normal = (self.mesh.normals[indices[0]] * weights[0]
                + self.mesh.normals[indices[1]] * weights[1]
                + self.mesh.normals[indices[2]] * weights[2])
                .normalize_or_zero();
            (height, normal)
        })
    }
}

fn triangle_bin_bounds(mesh: &Mesh, triangle: &[u32], dimension: usize) -> [usize; 4] {
    let mut minimum = Vec2::splat(f32::MAX);
    let mut maximum = Vec2::splat(f32::MIN);
    for &index in triangle {
        let point = mesh.vertices[index as usize].truncate();
        minimum = minimum.min(point);
        maximum = maximum.max(point);
    }
    [
        bin_coordinate(minimum.x, dimension),
        bin_coordinate(maximum.x, dimension),
        bin_coordinate(minimum.y, dimension),
        bin_coordinate(maximum.y, dimension),
    ]
}

fn bin_coordinate(value: f32, dimension: usize) -> usize {
    (value.clamp(0.0, 1.0) * dimension as f32)
        .floor()
        .min((dimension - 1) as f32) as usize
}

fn triangle_touches_bounds(vertices: [Vec3; 3], bounds: BoundingBox) -> bool {
    let minimum_x = vertices
        .iter()
        .map(|vertex| vertex.x)
        .fold(f32::MAX, f32::min);
    let maximum_x = vertices
        .iter()
        .map(|vertex| vertex.x)
        .fold(f32::MIN, f32::max);
    let minimum_y = vertices
        .iter()
        .map(|vertex| vertex.y)
        .fold(f32::MAX, f32::min);
    let maximum_y = vertices
        .iter()
        .map(|vertex| vertex.y)
        .fold(f32::MIN, f32::max);
    maximum_x >= bounds.min.x
        && minimum_x <= bounds.max.x
        && maximum_y >= bounds.min.y
        && minimum_y <= bounds.max.y
}

fn barycentric(point: Vec2, positions: [Vec2; 3]) -> Option<[f32; 3]> {
    // Dense coastal edges produce thin, valid faces. A unit-scale f32 area
    // cutoff drops them, while f32 cancellation leaks the opposite vertex's
    // normal into a shared edge. Evaluate their projected weights in f64.
    let positions = positions.map(Vec2::as_dvec2);
    let point = point.as_dvec2();
    let denominator = (positions[1] - positions[0]).perp_dot(positions[2] - positions[0]);
    if denominator.abs() <= f64::EPSILON {
        return None;
    }
    let second = (point - positions[0]).perp_dot(positions[2] - positions[0]) / denominator;
    let third = (positions[1] - positions[0]).perp_dot(point - positions[0]) / denominator;
    let first = 1.0 - second - third;
    let epsilon = -1.0e-5;
    (first >= epsilon && second >= epsilon && third >= epsilon).then_some([
        first as f32,
        second as f32,
        third as f32,
    ])
}

fn smoothstep(value: f32) -> f32 {
    value * value * (3.0 - 2.0 * value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terrain_and_water_keep_the_same_bank_across_a_tile_boundary() {
        let left = Vec3::new(0.499_683_5, 0.615_732_4, 0.012_345_61);
        let right = Vec3::new(0.500_917_2, 0.615_384_6, 0.012_373_52);
        let triangle = |points: [Vec3; 3]| Mesh {
            vertices: points.to_vec(),
            normals: vec![Vec3::Z; 3],
            triangles: vec![0, 1, 2],
            uv: points.map(Vec3::truncate).to_vec(),
        };
        let ground = triangle([left, right, Vec3::new(0.499, 0.617, 0.024)]);
        let water = triangle([right, left, Vec3::new(0.501, 0.614, 0.012)]);
        let bounds = BoundingBox::default();
        let detail = MeshClipper::new(&ground).sliced_grid(bounds, 2, None, 0);
        let reduced = ground.sliced_grid(bounds, 2);
        let flowing = water.sliced_grid(bounds, 2);
        let contact = tile_cut(left, right, 0, 0.5);
        for (tile, bank) in [(2, left), (3, right)] {
            for point in [bank, contact] {
                assert!(flowing[tile].vertices.contains(&point));
                for land in [&detail[tile], &reduced[tile]] {
                    let i = land.vertices.iter().position(|&v| v == point).unwrap();
                    assert_eq!(land.uv[i], point.truncate());
                }
            }
        }
    }

    #[test]
    fn clipping_preserves_close_original_samples_on_the_domain_edge() {
        let a = Vec3::new(1.0, 0.5117433, 0.0000412867);
        let b = Vec3::new(1.0, 0.51174337, 0.0000413888);
        let mesh = Mesh {
            vertices: vec![a, b, Vec3::new(0.8, 0.7, 0.2)],
            normals: vec![Vec3::Z, (Vec3::Y + Vec3::Z).normalize(), Vec3::Z],
            triangles: vec![0, 1, 2],
            ..Mesh::default()
        };
        let clipped =
            MeshClipper::new(&mesh).sliced(BoundingBox::new(Vec3::ZERO, Vec3::ONE), None, 0);
        for point in [a, b] {
            assert!(
                clipped.vertices.contains(&point),
                "shared edge sample was rounded: {point:?}"
            );
        }
    }

    #[test]
    fn thin_coastal_faces_remain_sampleable_without_opposite_normal_leakage() {
        let a = Vec3::new(1.0, 0.75, 0.2);
        let b = Vec3::new(1.0, 0.75 + 1.0 / 65536.0, 0.3);
        let c = Vec3::new(1.0 - 1.0 / 4096.0, 1.0, 0.4);
        let midpoint = (a + b) * 0.5;
        let mesh = Mesh {
            vertices: vec![a, b, c],
            normals: vec![Vec3::Z, Vec3::Y, Vec3::X],
            triangles: vec![0, 1, 2],
            ..Mesh::default()
        };
        let (height, normal) = MeshSampler::new(&mesh)
            .sample(midpoint.truncate())
            .expect("thin boundary faces must support LOD morph sampling");
        assert!((height - midpoint.z).abs() < 1.0e-7);
        assert!((normal - (Vec3::Y + Vec3::Z).normalize()).length() < 1.0e-7);
    }

    #[test]
    fn neighbouring_groups_with_different_clamps_share_the_same_edge() {
        let mut fine = Mesh::delaunay(&[Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y]);
        fine.vertices.iter_mut().for_each(|vertex| vertex.z = 0.2);
        fine.calculate_normals();
        let mut coarse = Mesh::delaunay(&[Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y]);
        coarse.calculate_normals();
        let bounds = |left, right| {
            BoundingBox::new(
                Vec3::new(left, 0.0, f32::MIN),
                Vec3::new(right, 0.5, f32::MAX),
            )
        };
        for (left_mask, right_mask) in [
            (0, CLAMP_RIGHT),
            (CLAMP_LEFT, 0),
            (CLAMP_TOP, CLAMP_TOP | CLAMP_RIGHT),
            (CLAMP_TOP | CLAMP_LEFT, CLAMP_TOP),
            (CLAMP_BOTTOM, CLAMP_BOTTOM | CLAMP_RIGHT),
            (CLAMP_BOTTOM | CLAMP_LEFT, CLAMP_BOTTOM),
        ] {
            let left = MeshClipper::new(&fine).sliced(bounds(0.0, 0.5), Some(&coarse), left_mask);
            let right = MeshClipper::new(&fine).sliced(bounds(0.5, 1.0), Some(&coarse), right_mask);
            let mut compared = 0;
            for vertex in left
                .vertices
                .iter()
                .filter(|vertex| (vertex.x - 0.5).abs() < 1.0e-7)
            {
                let other = right
                    .vertices
                    .iter()
                    .find(|other| {
                        (other.x - vertex.x).abs() < 1.0e-7 && (other.y - vertex.y).abs() < 1.0e-7
                    })
                    .unwrap();
                assert!(
                    (vertex.z - other.z).abs() < 1.0e-6,
                    "neighbouring groups disagree at {vertex:?}: {other:?}"
                );
                compared += 1;
            }
            assert!(compared >= 2);
        }
    }

    fn assert_edges_follow_coarse(tiles: &[Mesh], coarse: &Mesh, bounds: BoundingBox) {
        let sampler = MeshSampler::new(coarse);
        let mut edges = 0;
        for tile in tiles {
            assert_eq!(tile.normals.len(), tile.vertices.len());
            assert_eq!(tile.uv.len(), tile.vertices.len());
            for triangle in tile.triangles.chunks_exact(3) {
                let vertices = [triangle[0], triangle[1], triangle[2]]
                    .map(|index| tile.vertices[index as usize]);
                assert!(
                    (vertices[1] - vertices[0])
                        .cross(vertices[2] - vertices[0])
                        .z
                        > 0.0
                );
                for edge in 0..3 {
                    let a = vertices[edge];
                    let b = vertices[(edge + 1) % 3];
                    let boundary = [
                        (0, bounds.min.x),
                        (0, bounds.max.x),
                        (1, bounds.min.y),
                        (1, bounds.max.y),
                    ]
                    .into_iter()
                    .any(|(axis, value)| {
                        (a[axis] - value).abs() < 1.0e-8 && (b[axis] - value).abs() < 1.0e-8
                    });
                    if !boundary {
                        continue;
                    }
                    for t in [0.0, 0.25, 0.5, 0.75, 1.0] {
                        let point = a.lerp(b, t);
                        let (height, _) = sampler.sample(point.truncate()).unwrap();
                        assert!(
                            (point.z - height).abs() < 1.0e-6,
                            "boundary segment leaves coarse surface at {point:?}, expected {height}"
                        );
                    }
                    edges += 1;
                }
            }
        }
        assert!(edges >= 4);
    }

    #[test]
    fn both_clippers_stitch_all_sides_and_corners_at_streaming_scale() {
        let corners = [Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y];
        let mut points = corners.to_vec();
        for t in [0.3, 0.7] {
            points.extend([
                Vec2::new(t, 0.0),
                Vec2::new(t, 1.0),
                Vec2::new(0.0, t),
                Vec2::new(1.0, t),
            ]);
        }
        for (minimum, extent) in [(0.0, 1.0), (17.0 / 64.0, 1.0 / 64.0)] {
            let mut coarse = Mesh::delaunay(&points);
            let mut fine = Mesh::delaunay(&corners);
            for mesh in [&mut fine, &mut coarse] {
                for vertex in &mut mesh.vertices {
                    vertex.z = if corners.contains(&vertex.truncate()) {
                        0.0
                    } else {
                        extent * 0.2
                    };
                    vertex.x = minimum + vertex.x * extent;
                    vertex.y = minimum + vertex.y * extent;
                }
                mesh.uv = mesh
                    .vertices
                    .iter()
                    .map(|vertex| vertex.truncate() * 0.7)
                    .collect();
                mesh.calculate_normals();
            }
            let bounds = BoundingBox::new(
                Vec3::new(minimum, minimum, f32::MIN),
                Vec3::new(minimum + extent, minimum + extent, f32::MAX),
            );
            for divisions in [1, 8] {
                let tiles = fine.sliced_grid_clamped(bounds, divisions, &coarse, 15);
                assert_edges_follow_coarse(&tiles, &coarse, bounds);
                let tiles =
                    MeshClipper::new(&fine).sliced_grid(bounds, divisions, Some(&coarse), 15);
                assert_edges_follow_coarse(&tiles, &coarse, bounds);
            }
        }
    }
}
