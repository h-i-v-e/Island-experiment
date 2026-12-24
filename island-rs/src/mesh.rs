#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    ops::Index,
};

use rayon::prelude::*;

use crate::{BoundingBox, Vec2, Vec3};

pub const CLAMP_TOP: u8 = 1;
pub const CLAMP_LEFT: u8 = 2;
pub const CLAMP_BOTTOM: u8 = 4;
pub const CLAMP_RIGHT: u8 = 8;

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Mesh {
    pub vertices: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub triangles: Vec<u32>,
    pub uv: Vec<Vec2>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NewVertexStencil {
    pub vertex: u32,
    pub surrounding: [u32; 4],
    pub count: u8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct EdgeSplitStencil {
    pub(crate) vertex: u32,
    pub(crate) edge: [u32; 2],
    pub(crate) interpolation: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct HeightConstraintResult {
    pub(crate) splits: Vec<EdgeSplitStencil>,
    pub(crate) edges: Vec<[u32; 2]>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TessellationResult {
    pub mesh: Mesh,
    pub new_vertices: Vec<NewVertexStencil>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SurfaceEdgeUse {
    edge: u64,
    face: usize,
    opposite: u32,
}

const MAX_SURFACE_EDGE_FLIP_PASSES: usize = 8;
const SURFACE_QUALITY_EPSILON: f32 = 1.0e-5;

/// Compact compressed-sparse-row mesh connectivity.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Adjacency {
    offsets: Vec<usize>,
    neighbours: Vec<usize>,
}

impl Adjacency {
    #[must_use]
    pub fn len(&self) -> usize {
        self.offsets.len().saturating_sub(1)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn iter(&self) -> impl Iterator<Item = &[usize]> {
        self.offsets
            .windows(2)
            .map(|range| &self.neighbours[range[0]..range[1]])
    }
}

impl Index<usize> for Adjacency {
    type Output = [usize];

    fn index(&self, index: usize) -> &Self::Output {
        &self.neighbours[self.offsets[index]..self.offsets[index + 1]]
    }
}

impl Mesh {
    /// Constructs a free-form Delaunay mesh with the Bowyer-Watson algorithm.
    #[must_use]
    pub fn delaunay(points: &[Vec2]) -> Self {
        if points.len() < 3 {
            return Self::default();
        }

        let point_count = points.len();
        let mut working_points = points.to_vec();
        working_points.extend([
            Vec2::new(-10.0, -10.0),
            Vec2::new(10.0, -10.0),
            Vec2::new(0.5, 10.0),
        ]);
        let mut triangles = vec![[point_count, point_count + 1, point_count + 2]];

        for point_index in 0..point_count {
            let point = working_points[point_index];
            let mut bad = Vec::new();
            for (triangle_index, triangle) in triangles.iter().enumerate() {
                if circumcircle_contains(
                    working_points[triangle[0]],
                    working_points[triangle[1]],
                    working_points[triangle[2]],
                    point,
                ) {
                    bad.push(triangle_index);
                }
            }

            let mut boundary = BTreeMap::<(usize, usize), (usize, usize, u8)>::new();
            for &triangle_index in &bad {
                let triangle = triangles[triangle_index];
                for (a, b) in [
                    (triangle[0], triangle[1]),
                    (triangle[1], triangle[2]),
                    (triangle[2], triangle[0]),
                ] {
                    let key = ordered_edge(a, b);
                    boundary
                        .entry(key)
                        .and_modify(|edge| edge.2 += 1)
                        .or_insert((a, b, 1));
                }
            }

            let mut bad = bad.into_iter().peekable();
            let mut triangle_index = 0;
            triangles.retain(|_| {
                let keep = bad.peek().copied() != Some(triangle_index);
                if !keep {
                    bad.next();
                }
                triangle_index += 1;
                keep
            });

            for (_, (a, b, count)) in boundary {
                if count != 1 {
                    continue;
                }
                let triangle = orient_triangle([a, b, point_index], &working_points);
                if triangle_area_2d(
                    working_points[triangle[0]],
                    working_points[triangle[1]],
                    working_points[triangle[2]],
                ) > f32::EPSILON
                {
                    triangles.push(triangle);
                }
            }
        }

        triangles.retain(|triangle| triangle.iter().all(|index| *index < point_count));
        let mut mesh = Self {
            vertices: points
                .iter()
                .map(|point| Vec3::new(point.x, point.y, 0.0))
                .collect(),
            normals: vec![Vec3::new(0.0, 0.0, 1.0); point_count],
            triangles: Vec::with_capacity(triangles.len() * 3),
            uv: points.to_vec(),
        };
        for triangle in triangles {
            mesh.triangles.extend(triangle.map(|index| index as u32));
        }
        mesh
    }

    /// Splits every irregular triangle into four triangles, sharing edge
    /// midpoints between neighbouring faces.
    #[must_use]
    pub fn tessellated(&self) -> Self {
        self.tessellated_attributed().mesh
    }

    pub(crate) fn tessellated_attributed(&self) -> TessellationResult {
        self.tessellated_faces_attributed(|_| true)
    }

    /// Adds detail to land triangles while conformingly stitching adjacent
    /// unsplit sea triangles to any new shared-edge midpoint.
    #[must_use]
    pub fn tessellated_above(&self, threshold: f32) -> Self {
        self.tessellated_where(|vertices| vertices.iter().any(|vertex| vertex.z > threshold))
    }

    /// Adds a second detail tier to coasts and high-relief land while leaving
    /// already-flat regions at their current density.
    #[must_use]
    pub fn tessellated_detail(&self, relief_threshold: f32) -> Self {
        self.tessellated_where(|vertices| {
            let minimum = vertices
                .iter()
                .map(|vertex| vertex.z)
                .fold(f32::MAX, f32::min);
            let maximum = vertices
                .iter()
                .map(|vertex| vertex.z)
                .fold(f32::MIN, f32::max);
            maximum > 0.0 && (minimum <= 0.0 || maximum - minimum > relief_threshold)
        })
    }

    /// Refines only faces incident to vertices whose local normal displacement
    /// is large relative to their mean connected-edge length. Flat regions are
    /// left untouched, including flat regions on an inclined plane.
    #[must_use]
    pub fn tessellated_displaced(&self, displacement_ratio: f32) -> Self {
        self.tessellated_displaced_attributed(displacement_ratio)
            .mesh
    }

    pub(crate) fn tessellated_displaced_attributed(
        &self,
        displacement_ratio: f32,
    ) -> TessellationResult {
        let adjacency = self.adjacency();
        let displaced: Vec<bool> = self
            .vertices
            .iter()
            .enumerate()
            .map(|(index, _)| {
                self.normal_displacement_ratio(&adjacency, index)
                    .is_some_and(|ratio| ratio.abs() > displacement_ratio)
            })
            .collect();
        self.tessellated_faces_attributed(|triangle| {
            triangle.iter().any(|&vertex| displaced[vertex as usize])
        })
    }

    /// Splits coastal side edges alongside adaptive interior refinement.
    /// The seaward partition and shared desert lattice stay fixed.
    pub(crate) fn tessellated_displaced_refining_boundary(&self, ratio: f32) -> TessellationResult {
        let adjacency = self.adjacency();
        let selected: Vec<bool> = self
            .vertices
            .iter()
            .enumerate()
            .map(|(index, _)| {
                self.normal_displacement_ratio(&adjacency, index)
                    .is_some_and(|value| value.abs() > ratio)
            })
            .collect();
        self.tessellated_incident_with_boundary(&selected, |a, b| {
            (a.x <= 0.0 && b.x <= 0.0) || (a.x >= 1.0 && b.x >= 1.0)
        })
    }

    pub(crate) fn tessellate_incident_preserving_boundary(
        &mut self,
        selected: &[bool],
    ) -> Vec<NewVertexStencil> {
        let TessellationResult { mesh, new_vertices } =
            self.tessellated_incident_with_boundary(selected, |_, _| false);
        *self = mesh;
        new_vertices
    }

    fn tessellated_incident_with_boundary(
        &self,
        selected: &[bool],
        refine_boundary: impl Fn(Vec3, Vec3) -> bool,
    ) -> TessellationResult {
        debug_assert_eq!(selected.len(), self.vertices.len());
        let boundary = self.perimeter_mask();
        let mut out = Self {
            vertices: self.vertices.clone(),
            uv: self.uv.clone(),
            ..Self::default()
        };
        let mut midpoints = HashMap::<u64, (u32, usize)>::new();
        let mut added = Vec::new();
        for triangle in self.triangles.chunks_exact(3) {
            let refine_interior = triangle.iter().any(|&v| selected[v as usize]);
            let [a, b, c] = [triangle[0], triangle[1], triangle[2]];
            for (left, right, opposite) in [(a, b, c), (a, c, b), (b, c, a)] {
                let perimeter = boundary[left as usize] && boundary[right as usize];
                let refine = if perimeter {
                    refine_boundary(self.vertices[left as usize], self.vertices[right as usize])
                } else {
                    refine_interior
                };
                if !refine {
                    continue;
                }
                midpoint(
                    left,
                    right,
                    opposite,
                    self,
                    &mut out,
                    &mut midpoints,
                    &mut added,
                );
            }
        }
        for triangle in self.triangles.chunks_exact(3) {
            let [a, b, c] = [triangle[0], triangle[1], triangle[2]];
            add_conforming_triangle(
                &mut out.triangles,
                a,
                b,
                c,
                conforming_midpoint(midpoints.get(&packed_edge(a, b)), c, &mut added),
                conforming_midpoint(midpoints.get(&packed_edge(a, c)), b, &mut added),
                conforming_midpoint(midpoints.get(&packed_edge(c, b)), a, &mut added),
            );
        }
        out.calculate_normals();
        TessellationResult {
            mesh: out,
            new_vertices: added,
        }
    }

    /// Returns signed displacement along the vertex normal relative to the
    /// average position of its neighbours, normalized by mean edge length.
    /// Positive values protrude out of the local surface.
    pub(crate) fn normal_displacement_ratio(
        &self,
        adjacency: &Adjacency,
        vertex: usize,
    ) -> Option<f32> {
        let neighbours = &adjacency[vertex];
        if neighbours.is_empty() {
            return None;
        }
        let position = self.vertices[vertex];
        let (position_total, edge_length_total) = neighbours.iter().fold(
            (Vec3::ZERO, 0.0_f32),
            |(position_total, edge_length_total), &neighbour| {
                let neighbour = self.vertices[neighbour];
                (
                    position_total + neighbour,
                    edge_length_total + neighbour.distance(position),
                )
            },
        );
        let inverse_count = 1.0 / neighbours.len() as f32;
        let mean_edge_length = edge_length_total * inverse_count;
        if mean_edge_length <= f32::EPSILON {
            return None;
        }
        let neighbour_average = position_total * inverse_count;
        let normal = self.normals.get(vertex).copied().unwrap_or(Vec3::Z);
        Some((position - neighbour_average).dot(normal) / mean_edge_length)
    }

    fn tessellated_where(&self, should_split: impl Fn([Vec3; 3]) -> bool) -> Self {
        self.tessellated_faces(|triangle| {
            should_split([
                self.vertices[triangle[0] as usize],
                self.vertices[triangle[1] as usize],
                self.vertices[triangle[2] as usize],
            ])
        })
    }

    fn tessellated_faces(&self, should_split: impl Fn([u32; 3]) -> bool) -> Self {
        self.tessellated_faces_attributed(should_split).mesh
    }

    fn tessellated_faces_attributed(
        &self,
        should_split: impl Fn([u32; 3]) -> bool,
    ) -> TessellationResult {
        let split: Vec<bool> = self
            .triangles
            .chunks_exact(3)
            .map(|triangle| should_split([triangle[0], triangle[1], triangle[2]]))
            .collect();
        let selected_faces = split.iter().filter(|&&selected| selected).count();
        let mut out = Self {
            vertices: self.vertices.clone(),
            normals: Vec::new(),
            triangles: Vec::with_capacity(selected_faces.saturating_mul(12)),
            uv: self.uv.clone(),
        };
        let mut midpoints =
            HashMap::<u64, (u32, usize)>::with_capacity(selected_faces.saturating_mul(3));
        let mut new_vertices = Vec::with_capacity(selected_faces.saturating_mul(3));
        for (face, triangle) in self.triangles.chunks_exact(3).enumerate() {
            let a = triangle[0];
            let b = triangle[1];
            let c = triangle[2];
            if !split[face] {
                continue;
            }
            let ab = midpoint(a, b, c, self, &mut out, &mut midpoints, &mut new_vertices);
            let bc = midpoint(b, c, a, self, &mut out, &mut midpoints, &mut new_vertices);
            let ca = midpoint(c, a, b, self, &mut out, &mut midpoints, &mut new_vertices);
            out.triangles
                .extend([a, ab, ca, ab, b, bc, ca, bc, c, ab, bc, ca]);
        }
        let conforming_indices = self
            .triangles
            .chunks_exact(3)
            .enumerate()
            .filter(|(face, _)| !split[*face])
            .map(|(_, triangle)| {
                let midpoint_count = [
                    packed_edge(triangle[0], triangle[1]),
                    packed_edge(triangle[0], triangle[2]),
                    packed_edge(triangle[2], triangle[1]),
                ]
                .iter()
                .filter(|edge| midpoints.contains_key(edge))
                .count();
                [3, 6, 9, 12][midpoint_count]
            })
            .sum::<usize>();
        out.triangles.reserve(conforming_indices);
        for (face, triangle) in self.triangles.chunks_exact(3).enumerate() {
            let a = triangle[0];
            let b = triangle[1];
            let c = triangle[2];
            if split[face] {
                continue;
            }
            add_conforming_triangle(
                &mut out.triangles,
                a,
                b,
                c,
                conforming_midpoint(midpoints.get(&packed_edge(a, b)), c, &mut new_vertices),
                conforming_midpoint(midpoints.get(&packed_edge(a, c)), b, &mut new_vertices),
                conforming_midpoint(midpoints.get(&packed_edge(c, b)), a, &mut new_vertices),
            );
        }
        out.calculate_normals();
        TessellationResult {
            mesh: out,
            new_vertices,
        }
    }

    pub(crate) fn tessellate_incident_to(
        &mut self,
        marked_vertices: &[bool],
    ) -> Vec<NewVertexStencil> {
        let source_triangles = std::mem::take(&mut self.triangles);
        let marked_count = marked_vertices.iter().filter(|&&marked| marked).count();
        let midpoint_capacity = marked_count.saturating_mul(6);
        let mut triangles = Vec::with_capacity(
            source_triangles
                .len()
                .saturating_add(marked_count.saturating_mul(54)),
        );
        let mut midpoints = HashMap::<(u32, u32), (u32, usize)>::with_capacity(midpoint_capacity);
        let mut added = Vec::with_capacity(midpoint_capacity);

        for triangle in source_triangles.chunks_exact(3) {
            let [a, b, c] = [triangle[0], triangle[1], triangle[2]];
            if ![a, b, c]
                .iter()
                .any(|&vertex| marked_vertices[vertex as usize])
            {
                continue;
            }
            let ab = midpoint_in_place(a, b, c, self, &mut midpoints, &mut added);
            let bc = midpoint_in_place(b, c, a, self, &mut midpoints, &mut added);
            let ca = midpoint_in_place(c, a, b, self, &mut midpoints, &mut added);
            triangles.extend([a, ab, ca, ab, b, bc, ca, bc, c, ab, bc, ca]);
        }
        for triangle in source_triangles.chunks_exact(3) {
            let [a, b, c] = [triangle[0], triangle[1], triangle[2]];
            if [a, b, c]
                .iter()
                .any(|&vertex| marked_vertices[vertex as usize])
            {
                continue;
            }
            add_conforming_triangle(
                &mut triangles,
                a,
                b,
                c,
                conforming_midpoint(midpoints.get(&ordered_edge(a, b)), c, &mut added),
                conforming_midpoint(midpoints.get(&ordered_edge(a, c)), b, &mut added),
                conforming_midpoint(midpoints.get(&ordered_edge(c, b)), a, &mut added),
            );
        }
        self.triangles = triangles;
        self.normals.clear();
        added
    }

    /// Insert shared edge points and stitch every incident face. The fractions
    /// refer to the ordered input edges; existing positions remain unchanged.
    pub(crate) fn split_edges(
        &mut self,
        fractions: &BTreeMap<(u32, u32), f32>,
    ) -> Vec<EdgeSplitStencil> {
        let mut splits = Vec::with_capacity(fractions.len());
        let indices: BTreeMap<_, _> = fractions
            .iter()
            .map(|(&(a, b), &t)| {
                assert!(a < b && t > 0.0 && t < 1.0);
                let vertex = self.vertices.len() as u32;
                self.vertices
                    .push(self.vertices[a as usize].lerp(self.vertices[b as usize], t));
                if !self.uv.is_empty() {
                    self.uv
                        .push(self.uv[a as usize].lerp(self.uv[b as usize], t));
                }
                splits.push(EdgeSplitStencil {
                    vertex,
                    edge: [a, b],
                    interpolation: t,
                });
                ((a, b), vertex)
            })
            .collect();
        let triangles = std::mem::take(&mut self.triangles);
        self.triangles.reserve(triangles.len() + splits.len() * 6);
        for face in triangles.chunks_exact(3) {
            let [a, b, c] = [face[0], face[1], face[2]];
            add_conforming_triangle(
                &mut self.triangles,
                a,
                b,
                c,
                indices.get(&ordered_edge(a, b)).copied(),
                indices.get(&ordered_edge(a, c)).copied(),
                indices.get(&ordered_edge(c, b)).copied(),
            );
        }
        self.normals.clear();
        splits
    }

    pub(crate) fn constrain_height_plane(&mut self, height: f32) -> HeightConstraintResult {
        self.constrain_height_plane_with_boundary_order(height, false)
    }

    /// Uses one geometric interpolation direction on the fixed unit-square
    /// boundary, independent of each coastal section's local vertex IDs.
    pub(crate) fn constrain_coastal_height_plane(&mut self, height: f32) -> HeightConstraintResult {
        self.constrain_height_plane_with_boundary_order(height, true)
    }

    fn constrain_height_plane_with_boundary_order(
        &mut self,
        height: f32,
        canonical_boundary: bool,
    ) -> HeightConstraintResult {
        let source_triangles = std::mem::take(&mut self.triangles);
        let mut triangles = Vec::with_capacity(source_triangles.len() * 2);
        let mut intersections = HashMap::<(u32, u32), u32>::new();
        let mut result = HeightConstraintResult::default();

        for triangle in source_triangles.chunks_exact(3) {
            let triangle = [triangle[0], triangle[1], triangle[2]];
            let heights = triangle.map(|vertex| self.vertices[vertex as usize].z - height);
            let crosses = heights.iter().any(|value| *value > 0.0)
                && heights.iter().any(|value| *value < 0.0);
            if !crosses {
                triangles.extend(triangle);
                continue;
            }

            let land = clip_triangle_to_height_side(
                self,
                triangle,
                height,
                true,
                canonical_boundary,
                &mut intersections,
                &mut result.splits,
            );
            let sea = clip_triangle_to_height_side(
                self,
                triangle,
                height,
                false,
                canonical_boundary,
                &mut intersections,
                &mut result.splits,
            );
            triangulate_convex_polygon(&land, &mut triangles);
            triangulate_convex_polygon(&sea, &mut triangles);
        }

        self.triangles = triangles;
        result.edges = height_plane_boundary_edges(self, height);
        self.normals.clear();
        result
    }

    /// Improves the worst 3D triangle quality by repeatedly flipping local
    /// diagonals while retaining a valid height-field projection.
    pub(crate) fn optimize_surface_triangulation(&mut self) -> usize {
        self.optimize_surface_triangulation_preserving(|_, _| false)
    }

    /// Surface-aware edge optimization with caller-supplied feature edges.
    ///
    /// Vertex indices and attributes remain unchanged. Only pairs of manifold
    /// faces forming a convex projected quadrilateral are considered, and a
    /// flip must strictly improve their minimum 3D triangle quality.
    pub(crate) fn optimize_surface_triangulation_preserving(
        &mut self,
        is_protected: impl Fn(u32, u32) -> bool,
    ) -> usize {
        self.optimize_surface_triangulation_where_preserving(|_| true, is_protected)
    }

    /// Surface-aware edge optimization restricted to faces touching selected
    /// vertices, with caller-supplied feature edges retained.
    pub(crate) fn optimize_surface_triangulation_where_preserving(
        &mut self,
        is_selected: impl Fn(u32) -> bool,
        is_protected: impl Fn(u32, u32) -> bool,
    ) -> usize {
        self.flip_surface_edges_where_preserving(
            "mesh.surface_edge_flips",
            is_selected,
            is_protected,
            flipped_triangles,
        )
    }

    /// Repairs projected foldovers by replacing an invalid shared diagonal
    /// only when its alternative produces two positive-area faces.
    pub(crate) fn repair_projected_foldovers_preserving(
        &mut self,
        is_protected: impl Fn(u32, u32) -> bool,
    ) -> usize {
        self.flip_surface_edges_where_preserving(
            "mesh.projected_foldover_repair",
            |_| true,
            is_protected,
            repaired_foldover_triangles,
        )
    }

    #[cfg(test)]
    pub(crate) fn projected_foldover_count(&self) -> usize {
        self.triangles
            .chunks_exact(3)
            .filter(|triangle| {
                projected_area_twice(&self.vertices, [triangle[0], triangle[1], triangle[2]])
                    <= f64::EPSILON
            })
            .count()
    }

    fn flip_surface_edges_where_preserving(
        &mut self,
        stage: &'static str,
        is_selected: impl Fn(u32) -> bool,
        is_protected: impl Fn(u32, u32) -> bool,
        replacement: impl Fn(&[Vec3], [u32; 3], [u32; 3], [u32; 4]) -> Option<[[u32; 3]; 2]>,
    ) -> usize {
        let _timer = crate::profiling::StageTimer::new(stage);
        if self.triangles.len() < 6 {
            return 0;
        }

        let face_count = self.triangles.len() / 3;
        let mut edges = Vec::<SurfaceEdgeUse>::with_capacity(self.triangles.len());
        let mut changed_faces = vec![false; face_count];
        let mut total_flips = 0;

        for _ in 0..MAX_SURFACE_EDGE_FLIP_PASSES {
            edges.clear();
            for (face, triangle) in self.triangles.chunks_exact(3).enumerate() {
                let [a, b, c] = [triangle[0], triangle[1], triangle[2]];
                if ![a, b, c].iter().copied().any(&is_selected) {
                    continue;
                }
                edges.extend([
                    SurfaceEdgeUse {
                        edge: packed_edge(a, b),
                        face,
                        opposite: c,
                    },
                    SurfaceEdgeUse {
                        edge: packed_edge(b, c),
                        face,
                        opposite: a,
                    },
                    SurfaceEdgeUse {
                        edge: packed_edge(c, a),
                        face,
                        opposite: b,
                    },
                ]);
            }
            edges.sort_unstable_by_key(|edge| (edge.edge, edge.face));
            changed_faces.fill(false);
            let mut pass_flips = 0;
            let mut start = 0;

            while start < edges.len() {
                let edge = edges[start].edge;
                let end =
                    edges[start..].partition_point(|candidate| candidate.edge == edge) + start;
                if end - start == 2 {
                    let [left, right] = [edges[start], edges[start + 1]];
                    let a = (edge >> 32) as u32;
                    let b = edge as u32;
                    let c = left.opposite;
                    let d = right.opposite;
                    if !changed_faces[left.face]
                        && !changed_faces[right.face]
                        && c != d
                        && !is_protected(a, b)
                        && edges
                            .binary_search_by_key(&packed_edge(c, d), |candidate| candidate.edge)
                            .is_err()
                    {
                        let left_triangle = triangle_at(&self.triangles, left.face);
                        let right_triangle = triangle_at(&self.triangles, right.face);
                        if let Some([candidate_left, candidate_right]) =
                            replacement(&self.vertices, left_triangle, right_triangle, [a, b, c, d])
                        {
                            self.triangles[left.face * 3..left.face * 3 + 3]
                                .copy_from_slice(&candidate_left);
                            self.triangles[right.face * 3..right.face * 3 + 3]
                                .copy_from_slice(&candidate_right);
                            changed_faces[left.face] = true;
                            changed_faces[right.face] = true;
                            pass_flips += 1;
                        }
                    }
                }
                start = end;
            }

            total_flips += pass_flips;
            if pass_flips == 0 {
                break;
            }
        }

        if total_flips > 0 {
            self.calculate_normals();
        }
        total_flips
    }

    /// Applies the original perimeter-preserving Laplacian smoothing rule to
    /// XY position and elevation together.
    pub fn smooth(&mut self) {
        let adjacency = self.adjacency();
        self.smooth_with(&adjacency);
    }

    /// Smooths only land, preserving underwater vertices and the perimeter.
    pub fn smooth_land(&mut self) {
        let adjacency = self.adjacency();
        self.smooth_land_with(&adjacency);
    }

    /// Smooths only the seabed, preserving land and the perimeter.
    pub fn smooth_seabed(&mut self) {
        let adjacency = self.adjacency();
        self.smooth_seabed_with(&adjacency);
    }

    pub(crate) fn smooth_with(&mut self, adjacency: &Adjacency) {
        self.smooth_excluding(adjacency, |_| false, false);
    }

    pub(crate) fn smooth_land_with(&mut self, adjacency: &Adjacency) {
        self.smooth_excluding(adjacency, |vertex| vertex.z < 0.0, false);
    }

    pub(crate) fn smooth_seabed_with(&mut self, adjacency: &Adjacency) {
        self.smooth_excluding(adjacency, |vertex| vertex.z >= 0.0, false);
    }

    pub(crate) fn smooth_excluding(
        &mut self,
        adjacency: &Adjacency,
        exclude: impl Fn(Vec3) -> bool + Sync,
        preserve_projection: bool,
    ) {
        let perimeter = self.perimeter_mask();
        let mut moved: Vec<Vec3> = self
            .vertices
            .par_iter()
            .enumerate()
            .map(|(index, &vertex)| {
                if perimeter[index] || exclude(vertex) {
                    return vertex;
                }
                let (total, count) = adjacency[index]
                    .iter()
                    .filter_map(|&neighbour| {
                        let candidate = self.vertices[neighbour];
                        (!exclude(candidate)).then_some(candidate)
                    })
                    .fold((vertex, 1_u32), |(total, count), candidate| {
                        (total + candidate, count + 1)
                    });
                total / count as f32
            })
            .collect();
        if preserve_projection {
            self.keep_projected_orientation(&mut moved);
        }
        self.vertices = moved;
        if !self.uv.is_empty() {
            self.uv = self
                .vertices
                .par_iter()
                .map(|vertex| vertex.truncate())
                .collect();
        }
        self.calculate_normals();
    }

    pub(crate) fn keep_projected_orientation(&self, moved: &mut [Vec3]) {
        // Reset only the XY moves involved in a new fold. A reset can affect
        // adjacent faces, so recheck the result while preserving smoothed Z.
        for _ in 0..4 {
            let mut changed = false;
            for triangle in self.triangles.chunks_exact(3) {
                let corners = [triangle[0], triangle[1], triangle[2]];
                if projected_area_twice(moved, corners) > f64::EPSILON
                    || projected_area_twice(&self.vertices, corners) <= f64::EPSILON
                {
                    continue;
                }
                for index in corners.map(|index| index as usize) {
                    moved[index] = self.vertices[index].truncate().extend(moved[index].z);
                }
                changed = true;
            }
            if !changed {
                return;
            }
        }
        for (point, original) in moved.iter_mut().zip(&self.vertices) {
            *point = original.truncate().extend(point.z);
        }
    }

    #[must_use]
    pub fn adjacency(&self) -> Adjacency {
        let vertex_count = self.vertices.len();
        let mut counts = vec![0_usize; vertex_count];
        for triangle in self.triangles.chunks_exact(3) {
            for (a, b) in [
                (triangle[0], triangle[1]),
                (triangle[1], triangle[2]),
                (triangle[2], triangle[0]),
            ] {
                let (a, b) = (a as usize, b as usize);
                counts[a] += 1;
                counts[b] += 1;
            }
        }
        let mut offsets = Vec::with_capacity(vertex_count + 1);
        offsets.push(0);
        for count in counts {
            offsets.push(offsets.last().copied().unwrap_or_default() + count);
        }
        let mut cursor = offsets[..vertex_count].to_vec();
        let mut neighbours = vec![0_usize; *offsets.last().unwrap_or(&0)];
        for triangle in self.triangles.chunks_exact(3) {
            for (a, b) in [
                (triangle[0], triangle[1]),
                (triangle[1], triangle[2]),
                (triangle[2], triangle[0]),
            ] {
                let (a, b) = (a as usize, b as usize);
                neighbours[cursor[a]] = b;
                cursor[a] += 1;
                neighbours[cursor[b]] = a;
                cursor[b] += 1;
            }
        }
        for range in offsets.windows(2) {
            neighbours[range[0]..range[1]].sort_unstable();
        }
        let mut compact_offsets = Vec::with_capacity(vertex_count + 1);
        let mut write = 0;
        for range in offsets.windows(2) {
            compact_offsets.push(write);
            let mut previous = None;
            for read in range[0]..range[1] {
                let neighbour = neighbours[read];
                if previous == Some(neighbour) {
                    continue;
                }
                neighbours[write] = neighbour;
                write += 1;
                previous = Some(neighbour);
            }
        }
        compact_offsets.push(write);
        neighbours.truncate(write);
        Adjacency {
            offsets: compact_offsets,
            neighbours,
        }
    }

    #[must_use]
    pub fn perimeter_vertices(&self) -> BTreeSet<usize> {
        self.perimeter_mask()
            .into_iter()
            .enumerate()
            .filter_map(|(vertex, perimeter)| perimeter.then_some(vertex))
            .collect()
    }

    pub(crate) fn perimeter_mask(&self) -> Vec<bool> {
        let vertex_count = self.vertices.len();
        let mut perimeter = vec![false; vertex_count];
        if self.triangles.len() < 3 {
            return perimeter;
        }

        // Group each undirected edge by its lower endpoint. Sorting the small
        // groups avoids a global sort of all triangle edges on detailed meshes.
        let mut offsets = vec![0_usize; vertex_count + 1];
        for triangle in self.triangles.chunks_exact(3) {
            for (a, b) in [
                (triangle[0], triangle[1]),
                (triangle[1], triangle[2]),
                (triangle[2], triangle[0]),
            ] {
                offsets[a.min(b) as usize + 1] += 1;
            }
        }
        for vertex in 0..vertex_count {
            offsets[vertex + 1] += offsets[vertex];
        }
        let mut neighbours = vec![0_u32; offsets[vertex_count]];
        let mut cursor = offsets[..vertex_count].to_vec();
        for triangle in self.triangles.chunks_exact(3) {
            for (a, b) in [
                (triangle[0], triangle[1]),
                (triangle[1], triangle[2]),
                (triangle[2], triangle[0]),
            ] {
                let (a, b) = ordered_edge(a, b);
                neighbours[cursor[a as usize]] = b;
                cursor[a as usize] += 1;
            }
        }
        for (vertex, range) in offsets.windows(2).enumerate() {
            let edges = &mut neighbours[range[0]..range[1]];
            edges.sort_unstable();
            let mut start = 0;
            while start < edges.len() {
                let neighbour = edges[start];
                let mut end = start + 1;
                while end < edges.len() && edges[end] == neighbour {
                    end += 1;
                }
                // Exactly one incident face defines a boundary, including holes.
                // Do not treat odd non-manifold incidence as a boundary.
                if end - start == 1 {
                    perimeter[vertex] = true;
                    perimeter[neighbour as usize] = true;
                }
                start = end;
            }
        }
        perimeter
    }

    pub fn calculate_normals(&mut self) {
        self.normals.clear();
        self.normals.resize(self.vertices.len(), Vec3::default());
        for triangle in self.triangles.chunks_exact(3) {
            let (a, b, c) = (
                triangle[0] as usize,
                triangle[1] as usize,
                triangle[2] as usize,
            );
            let normal =
                (self.vertices[b] - self.vertices[a]).cross(self.vertices[c] - self.vertices[a]);
            self.normals[a] += normal;
            self.normals[b] += normal;
            self.normals[c] += normal;
        }
        self.normals.iter_mut().for_each(|normal| {
            *normal = normal.try_normalize().unwrap_or(Vec3::Z);
        });
    }

    #[must_use]
    pub fn surface_area_xy(&self) -> f32 {
        self.triangles
            .chunks_exact(3)
            .map(|triangle| {
                triangle_area_2d(
                    self.vertices[triangle[0] as usize].truncate(),
                    self.vertices[triangle[1] as usize].truncate(),
                    self.vertices[triangle[2] as usize].truncate(),
                ) * 0.5
            })
            .sum()
    }

    /// Consumes the mesh and geometrically clips away everything below a
    /// horizontal plane. Surviving vertices are compacted and shared edge
    /// intersections are inserted once, retaining normals and UVs.
    #[must_use]
    pub(crate) fn clipped_above(self, minimum_z: f32) -> Self {
        if self.vertices.iter().all(|vertex| vertex.z >= minimum_z) {
            let mut output = self;
            output.remove_unused_vertices();
            return output;
        }

        let has_normals = self.normals.len() == self.vertices.len();
        let has_uv = self.uv.len() == self.vertices.len();
        let mut output = Self {
            vertices: Vec::with_capacity(self.vertices.len()),
            normals: if has_normals {
                Vec::with_capacity(self.normals.len())
            } else {
                Vec::new()
            },
            triangles: Vec::with_capacity(self.triangles.len()),
            uv: if has_uv {
                Vec::with_capacity(self.uv.len())
            } else {
                Vec::new()
            },
        };
        let mut vertex_remap = vec![u32::MAX; self.vertices.len()];
        let mut edge_remap = HashMap::<(u32, u32), u32>::new();

        for triangle in self.triangles.chunks_exact(3) {
            let (polygon, length) = clip_triangle_above(
                [triangle[0], triangle[1], triangle[2]],
                &self.vertices,
                minimum_z,
            );
            if length < 3 {
                continue;
            }
            let mut mapped = [0_u32; 4];
            for (destination, vertex) in mapped[..length].iter_mut().zip(polygon) {
                *destination = map_height_clip_vertex(
                    vertex,
                    minimum_z,
                    &self,
                    has_normals,
                    has_uv,
                    &mut vertex_remap,
                    &mut edge_remap,
                    &mut output,
                );
            }
            for index in 1..length - 1 {
                let triangle = [mapped[0], mapped[index], mapped[index + 1]];
                if triangle[0] != triangle[1]
                    && triangle[1] != triangle[2]
                    && triangle[2] != triangle[0]
                {
                    output.triangles.extend(triangle);
                }
            }
        }
        output.remove_unused_vertices();
        output
    }

    fn remove_unused_vertices(&mut self) {
        let mut used = vec![false; self.vertices.len()];
        for &vertex in &self.triangles {
            used[vertex as usize] = true;
        }
        if used.iter().all(|&used| used) {
            return;
        }

        let has_normals = self.normals.len() == self.vertices.len();
        let has_uv = self.uv.len() == self.vertices.len();
        let mut remap = vec![u32::MAX; self.vertices.len()];
        let mut vertices = Vec::with_capacity(self.vertices.len());
        let mut normals = Vec::with_capacity(self.normals.len());
        let mut uv = Vec::with_capacity(self.uv.len());
        for (source, (&position, &used)) in self.vertices.iter().zip(&used).enumerate() {
            if !used {
                continue;
            }
            remap[source] = vertices.len() as u32;
            vertices.push(position);
            if has_normals {
                normals.push(self.normals[source]);
            }
            if has_uv {
                uv.push(self.uv[source]);
            }
        }
        self.triangles
            .iter_mut()
            .for_each(|vertex| *vertex = remap[*vertex as usize]);
        self.vertices = vertices;
        self.normals = normals;
        self.uv = uv;
    }

    #[must_use]
    pub fn sliced(&self, bounds: BoundingBox) -> Self {
        if bounds == BoundingBox::default() {
            return self.clone();
        }
        self.sliced_grid(bounds, 1).pop().unwrap_or_default()
    }

    /// Geometrically clips a rectangular region into a fixed grid in one
    /// source-triangle pass. Sibling tile edges therefore contain identical
    /// boundary points rather than overlapping whole triangles.
    #[must_use]
    pub fn sliced_grid(&self, bounds: BoundingBox, divisions: usize) -> Vec<Self> {
        self.sliced_grid_unclamped(bounds, divisions)
    }

    /// Clips a fixed grid without welding vertices across distinct UV charts.
    /// Atlas UVs are interpolated within each source face and remain separate
    /// at chart seams, including seams passing through grid corners.
    #[must_use]
    pub fn sliced_grid_preserving_uv_seams(
        &self,
        bounds: BoundingBox,
        divisions: usize,
    ) -> Vec<Self> {
        self.sliced_grid_impl(bounds, divisions, true, |position, uv| ClipVertexKey {
            position: VertexKey::from(position),
            uv: uv.unwrap_or_default().to_array().map(f32::to_bits),
        })
    }

    /// Clips atlas geometry and clamps heights/normals to a coarser boundary,
    /// retaining separate chart vertices and interpolating only the fine UVs.
    #[must_use]
    pub fn sliced_grid_clamped_preserving_uv_seams(
        &self,
        bounds: BoundingBox,
        divisions: usize,
        coarser: &Self,
        clamp_sides: u8,
    ) -> Vec<Self> {
        let mut output = self.sliced_grid_preserving_uv_seams(bounds, divisions);
        if clamp_sides != 0
            && let Some(coarse_patch) = coarser.sliced_grid_unclamped(bounds, 1).pop()
        {
            clamp_grid_boundaries(&mut output, &coarse_patch, bounds, clamp_sides);
        }
        output
    }

    /// Clips a fixed grid and projects selected outer edges onto a coarser LOD.
    /// Splits fine edges at every coarser boundary bend before projecting their
    /// height and normal, so the complete edge follows the coarse surface.
    #[must_use]
    pub fn sliced_grid_clamped(
        &self,
        bounds: BoundingBox,
        divisions: usize,
        coarser: &Self,
        clamp_sides: u8,
    ) -> Vec<Self> {
        let mut output = self.sliced_grid_unclamped(bounds, divisions);
        if clamp_sides == 0 {
            return output;
        }
        let Some(coarse_patch) = coarser.sliced_grid_unclamped(bounds, 1).pop() else {
            return output;
        };
        clamp_grid_boundaries(&mut output, &coarse_patch, bounds, clamp_sides);
        output
    }

    fn sliced_grid_unclamped(&self, bounds: BoundingBox, divisions: usize) -> Vec<Self> {
        self.sliced_grid_impl(bounds, divisions, false, |position, _| {
            VertexKey::from(position)
        })
    }

    fn sliced_grid_impl<K: Eq + std::hash::Hash>(
        &self,
        bounds: BoundingBox,
        divisions: usize,
        preserve_uv_seams: bool,
        vertex_key: impl Fn(Vec3, Option<Vec2>) -> K + Copy,
    ) -> Vec<Self> {
        if divisions == 0 {
            return Vec::new();
        }

        let width = bounds.max.x - bounds.min.x;
        let height = bounds.max.y - bounds.min.y;
        if width <= 0.0 || height <= 0.0 {
            return vec![Self::default(); divisions * divisions];
        }

        let tile_count = divisions * divisions;
        let mut output = vec![Self::default(); tile_count];
        let mut remaps: Vec<HashMap<K, u32>> = (0..tile_count).map(|_| HashMap::new()).collect();
        let coordinate = |value: f32, minimum: f32, span: f32| {
            (((value - minimum) / span * divisions as f32).floor() as usize).min(divisions - 1)
        };

        for triangle in self.triangles.chunks_exact(3) {
            let indices = [triangle[0], triangle[1], triangle[2]];
            let vertices = [
                self.vertices[indices[0] as usize],
                self.vertices[indices[1] as usize],
                self.vertices[indices[2] as usize],
            ];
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
                        self,
                        indices,
                        tile_bounds,
                        &mut output[tile],
                        &mut remaps[tile],
                        vertex_key,
                    );
                }
            }
        }
        canonicalize_grid_corners(&mut output, bounds, divisions, preserve_uv_seams);
        output
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct ClipVertexKey {
    position: VertexKey,
    uv: [u32; 2],
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct VertexKey([u32; 3]);

impl From<Vec3> for VertexKey {
    fn from(value: Vec3) -> Self {
        Self([value.x.to_bits(), value.y.to_bits(), value.z.to_bits()])
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum HeightClipVertex {
    Existing(u32),
    Edge {
        from: u32,
        to: u32,
        interpolation: f32,
    },
}

fn clip_triangle_above(
    triangle: [u32; 3],
    vertices: &[Vec3],
    minimum_z: f32,
) -> ([HeightClipVertex; 4], usize) {
    let mut output = [HeightClipVertex::Existing(0); 4];
    let mut length = 0;
    let mut previous = triangle[2];
    let mut previous_inside = vertices[previous as usize].z >= minimum_z;
    for current in triangle {
        let current_inside = vertices[current as usize].z >= minimum_z;
        if current_inside != previous_inside {
            let previous_z = vertices[previous as usize].z;
            let current_z = vertices[current as usize].z;
            let intersection = if is_on_height_plane(previous_z, minimum_z) {
                HeightClipVertex::Existing(previous)
            } else if is_on_height_plane(current_z, minimum_z) {
                HeightClipVertex::Existing(current)
            } else {
                let [from, to] = height_interpolation_edge(vertices, [previous, current], true);
                let from_z = vertices[from as usize].z;
                let to_z = vertices[to as usize].z;
                HeightClipVertex::Edge {
                    from,
                    to,
                    interpolation: (minimum_z - from_z) / (to_z - from_z),
                }
            };
            push_height_clip_vertex(&mut output, &mut length, intersection);
        }
        if current_inside {
            push_height_clip_vertex(
                &mut output,
                &mut length,
                HeightClipVertex::Existing(current),
            );
        }
        previous = current;
        previous_inside = current_inside;
    }
    if length > 1 && output[0] == output[length - 1] {
        length -= 1;
    }
    (output, length)
}

fn is_on_height_plane(height: f32, plane: f32) -> bool {
    (height - plane).to_bits().trailing_zeros() >= 31
}

fn push_height_clip_vertex(
    output: &mut [HeightClipVertex; 4],
    length: &mut usize,
    vertex: HeightClipVertex,
) {
    if *length == 0 || output[*length - 1] != vertex {
        output[*length] = vertex;
        *length += 1;
    }
}

#[allow(clippy::too_many_arguments)]
fn map_height_clip_vertex(
    vertex: HeightClipVertex,
    minimum_z: f32,
    source: &Mesh,
    has_normals: bool,
    has_uv: bool,
    vertex_remap: &mut [u32],
    edge_remap: &mut HashMap<(u32, u32), u32>,
    output: &mut Mesh,
) -> u32 {
    match vertex {
        HeightClipVertex::Existing(source_vertex) => {
            let mapped = &mut vertex_remap[source_vertex as usize];
            if *mapped == u32::MAX {
                *mapped = output.vertices.len() as u32;
                output
                    .vertices
                    .push(source.vertices[source_vertex as usize]);
                if has_normals {
                    output.normals.push(source.normals[source_vertex as usize]);
                }
                if has_uv {
                    output.uv.push(source.uv[source_vertex as usize]);
                }
            }
            *mapped
        }
        HeightClipVertex::Edge {
            from,
            to,
            interpolation,
        } => {
            let key = ordered_edge(from, to);
            *edge_remap.entry(key).or_insert_with(|| {
                let mapped = output.vertices.len() as u32;
                let mut position = source.vertices[from as usize]
                    .lerp(source.vertices[to as usize], interpolation);
                position.z = minimum_z;
                output.vertices.push(position);
                if has_normals {
                    output.normals.push(
                        source.normals[from as usize]
                            .lerp(source.normals[to as usize], interpolation)
                            .normalize_or_zero(),
                    );
                }
                if has_uv {
                    output
                        .uv
                        .push(source.uv[from as usize].lerp(source.uv[to as usize], interpolation));
                }
                mapped
            })
        }
    }
}

fn append_clipped_triangle<K: Eq + std::hash::Hash>(
    source: &Mesh,
    indices: [u32; 3],
    bounds: BoundingBox,
    output: &mut Mesh,
    remap: &mut HashMap<K, u32>,
    vertex_key: impl Fn(Vec3, Option<Vec2>) -> K,
) {
    let positions = indices.map(|index| source.vertices[index as usize]);
    let normals = indices.map(|index| source.normals[index as usize]);
    let uv = match indices.map(|index| source.uv.get(index as usize).copied()) {
        [Some(a), Some(b), Some(c)] => Some([a, b, c]),
        _ => None,
    };
    let mut first = [Vec3::ZERO; 8];
    first[..3].copy_from_slice(&positions);
    let mut second = [Vec3::ZERO; 8];
    let mut length = clip_polygon(&first[..3], &mut second, 0, bounds.min.x, true);
    length = clip_polygon(&second[..length], &mut first, 0, bounds.max.x, false);
    length = clip_polygon(&first[..length], &mut second, 1, bounds.min.y, true);
    length = clip_polygon(&second[..length], &mut first, 1, bounds.max.y, false);
    if length < 3 {
        return;
    }

    let mut mapped = [0_u32; 8];
    for (index, &point) in first[..length].iter().enumerate() {
        let (mut position, normal, mut vertex_uv) =
            interpolate_triangle(point.truncate(), positions, normals, uv);
        // A cut along an original edge is independent of the third corner.
        // Only a tile corner inside the face needs the plane interpolation.
        if !is_tile_corner(point, bounds) {
            position = point;
            if uv.is_some_and(|uv| uv == positions.map(Vec3::truncate)) {
                vertex_uv = Some(point.truncate());
            }
        }
        let key = vertex_key(position, vertex_uv);
        mapped[index] = *remap.entry(key).or_insert_with(|| {
            let mapped = output.vertices.len() as u32;
            output.vertices.push(position);
            output.normals.push(normal);
            if let Some(vertex_uv) = vertex_uv {
                output.uv.push(vertex_uv);
            }
            mapped
        });
    }
    for index in 1..length - 1 {
        let triangle = [mapped[0], mapped[index], mapped[index + 1]];
        if triangle[0] != triangle[1] && triangle[1] != triangle[2] && triangle[2] != triangle[0] {
            output.triangles.extend(triangle);
        }
    }
}

pub(crate) fn is_tile_corner(point: Vec3, bounds: BoundingBox) -> bool {
    [bounds.min.x, bounds.max.x].contains(&point.x)
        && [bounds.min.y, bounds.max.y].contains(&point.y)
}

/// Both terrain and water clip the same edge, often in opposite directions.
/// Always start at the lower coordinate so every tile gets the same XYZ.
pub(crate) fn tile_cut(a: Vec3, b: Vec3, axis: usize, boundary: f32) -> Vec3 {
    let (from, to) = if a[axis] < b[axis] { (a, b) } else { (b, a) };
    let t = (f64::from(boundary) - f64::from(from[axis]))
        / (f64::from(to[axis]) - f64::from(from[axis]));
    let mut point = from.as_dvec3().lerp(to.as_dvec3(), t).as_vec3();
    point[axis] = boundary;
    point
}

fn clip_polygon(
    input: &[Vec3],
    output: &mut [Vec3; 8],
    axis: usize,
    boundary: f32,
    keep_greater: bool,
) -> usize {
    if input.is_empty() {
        return 0;
    }
    let component = |point: Vec3| if axis == 0 { point.x } else { point.y };
    let inside = |point: Vec3| {
        if keep_greater {
            component(point) >= boundary
        } else {
            component(point) <= boundary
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
                let intersection = tile_cut(previous, current, axis, boundary);
                push_clip_point(output, &mut length, intersection);
            }
        }
        if current_inside {
            push_clip_point(output, &mut length, current);
        }
        previous = current;
        previous_inside = current_inside;
    }
    if length > 1
        && output[0]
            .truncate()
            .distance_squared(output[length - 1].truncate())
            <= f32::EPSILON.powi(2)
    {
        length -= 1;
    }
    length
}

fn push_clip_point(output: &mut [Vec3; 8], length: &mut usize, point: Vec3) {
    if *length == 0
        || output[*length - 1]
            .truncate()
            .distance_squared(point.truncate())
            > f32::EPSILON.powi(2)
    {
        output[*length] = point;
        *length += 1;
    }
}

fn interpolate_triangle(
    point: Vec2,
    positions: [Vec3; 3],
    normals: [Vec3; 3],
    uv: Option<[Vec2; 3]>,
) -> (Vec3, Vec3, Option<Vec2>) {
    for index in 0..3 {
        if point == positions[index].truncate() {
            return (
                positions[index],
                normals[index],
                uv.map(|values| values[index]),
            );
        }
    }
    let a = positions[0].truncate();
    let b = positions[1].truncate();
    let c = positions[2].truncate();
    let denominator = (b.y - c.y) * (a.x - c.x) + (c.x - b.x) * (a.y - c.y);
    let longest_projected_edge_squared = [b - a, c - b, a - c]
        .into_iter()
        .map(Vec2::length_squared)
        .fold(0.0_f32, f32::max);
    let minimum_stable_area = longest_projected_edge_squared * f32::EPSILON * 8.0;
    if !denominator.is_finite() || denominator.abs() <= minimum_stable_area {
        return interpolate_projected_edge(point, positions, normals, uv);
    }
    let first = ((b.y - c.y) * (point.x - c.x) + (c.x - b.x) * (point.y - c.y)) / denominator;
    let second = ((c.y - a.y) * (point.x - c.x) + (a.x - c.x) * (point.y - c.y)) / denominator;
    let third = 1.0 - first - second;
    let position = Vec3::new(
        point.x,
        point.y,
        positions[0].z * first + positions[1].z * second + positions[2].z * third,
    );
    let normal =
        (normals[0] * first + normals[1] * second + normals[2] * third).normalize_or_zero();
    let vertex_uv = uv.map(|values| values[0] * first + values[1] * second + values[2] * third);
    (position, normal, vertex_uv)
}

fn interpolate_projected_edge(
    point: Vec2,
    positions: [Vec3; 3],
    normals: [Vec3; 3],
    uv: Option<[Vec2; 3]>,
) -> (Vec3, Vec3, Option<Vec2>) {
    let (from, to, edge, squared_length) = [(0, 1), (1, 2), (2, 0)]
        .into_iter()
        .map(|(from, to)| {
            let edge = positions[to].truncate() - positions[from].truncate();
            (from, to, edge, edge.length_squared())
        })
        .max_by(|left, right| left.3.total_cmp(&right.3))
        .expect("a triangle always has three edges");
    if !squared_length.is_finite() || squared_length <= f32::MIN_POSITIVE {
        return (
            positions[from],
            normals[from],
            uv.map(|values| values[from]),
        );
    }
    let interpolation =
        ((point - positions[from].truncate()).dot(edge) / squared_length).clamp(0.0, 1.0);
    let position = Vec3::new(
        point.x,
        point.y,
        (positions[to].z - positions[from].z).mul_add(interpolation, positions[from].z),
    );
    let normal = normals[from]
        .lerp(normals[to], interpolation)
        .normalize_or_zero();
    let vertex_uv = uv.map(|values| values[from].lerp(values[to], interpolation));
    (position, normal, vertex_uv)
}

#[derive(Clone, Copy, Debug)]
struct BoundarySample {
    coordinate: f32,
    height: f32,
    normal: Vec3,
}

#[derive(Clone, Copy, Debug)]
struct GridCornerSample {
    height: f32,
    normal: Vec3,
    uv: Vec2,
}

fn canonicalize_grid_corners(
    meshes: &mut [Mesh],
    bounds: BoundingBox,
    divisions: usize,
    preserve_uv_seams: bool,
) {
    let width = bounds.max.x - bounds.min.x;
    let height = bounds.max.y - bounds.min.y;
    let coordinate_scale = [bounds.min.x, bounds.min.y, bounds.max.x, bounds.max.y]
        .into_iter()
        .map(f32::abs)
        .fold(1.0_f32, f32::max);
    let epsilon = coordinate_scale * f32::EPSILON * 4.0;
    if preserve_uv_seams {
        // Atlas meshes may already include cave lips: several surfaces can
        // cross one XY grid corner at different heights. Snap XY only; retain
        // each surface's height, normal and chart UV rather than joining it
        // to whichever surface happens to have the greatest elevation.
        for mesh in meshes {
            for vertex in &mut mesh.vertices {
                let grid_x = ((vertex.x - bounds.min.x) / width * divisions as f32).round();
                let grid_y = ((vertex.y - bounds.min.y) / height * divisions as f32).round();
                let x = bounds.min.x + width * grid_x / divisions as f32;
                let y = bounds.min.y + height * grid_y / divisions as f32;
                if (vertex.x - x).abs() <= epsilon && (vertex.y - y).abs() <= epsilon {
                    vertex.x = x;
                    vertex.y = y;
                }
            }
        }
        return;
    }
    for grid_y in 0..=divisions {
        let y = bounds.min.y + height * grid_y as f32 / divisions as f32;
        let first_tile_y = grid_y.saturating_sub(1).min(divisions - 1);
        let last_tile_y = grid_y.min(divisions - 1);
        for grid_x in 0..=divisions {
            let x = bounds.min.x + width * grid_x as f32 / divisions as f32;
            let first_tile_x = grid_x.saturating_sub(1).min(divisions - 1);
            let last_tile_x = grid_x.min(divisions - 1);
            let mut canonical = None;
            for tile_y in first_tile_y..=last_tile_y {
                for tile_x in first_tile_x..=last_tile_x {
                    let mesh = &meshes[tile_y * divisions + tile_x];
                    for (index, vertex) in mesh.vertices.iter().enumerate() {
                        if (vertex.x - x).abs() <= epsilon && (vertex.y - y).abs() <= epsilon {
                            let candidate = GridCornerSample {
                                height: vertex.z,
                                normal: mesh.normals.get(index).copied().unwrap_or(Vec3::Z),
                                uv: mesh.uv.get(index).copied().unwrap_or(Vec2::new(x, y)),
                            };
                            if canonical.is_none_or(|current| {
                                corner_sample_order(candidate, current).is_gt()
                            }) {
                                canonical = Some(candidate);
                            }
                        }
                    }
                }
            }
            let Some(canonical) = canonical else {
                continue;
            };
            for tile_y in first_tile_y..=last_tile_y {
                for tile_x in first_tile_x..=last_tile_x {
                    let mesh = &mut meshes[tile_y * divisions + tile_x];
                    for (index, vertex) in mesh.vertices.iter_mut().enumerate() {
                        if (vertex.x - x).abs() <= epsilon && (vertex.y - y).abs() <= epsilon {
                            vertex.x = x;
                            vertex.y = y;
                            vertex.z = canonical.height;
                            if let Some(normal) = mesh.normals.get_mut(index) {
                                *normal = canonical.normal;
                            }
                            if let Some(uv) = mesh.uv.get_mut(index) {
                                *uv = canonical.uv;
                            }
                        }
                    }
                }
            }
        }
    }
}

fn corner_sample_order(a: GridCornerSample, b: GridCornerSample) -> std::cmp::Ordering {
    a.height
        .total_cmp(&b.height)
        .then_with(|| a.normal.x.total_cmp(&b.normal.x))
        .then_with(|| a.normal.y.total_cmp(&b.normal.y))
        .then_with(|| a.normal.z.total_cmp(&b.normal.z))
}

pub(crate) fn clamp_grid_boundaries(
    meshes: &mut [Mesh],
    coarse_patch: &Mesh,
    bounds: BoundingBox,
    clamp_sides: u8,
) {
    let profiles = [CLAMP_TOP, CLAMP_LEFT, CLAMP_BOTTOM, CLAMP_RIGHT].map(|side| {
        (clamp_sides & side != 0).then(|| boundary_profile(coarse_patch, bounds, side))
    });
    // LOD0 clipping canonicalizes coordinates to 1e-7. Small streaming groups
    // must still recognize those rounded points as lying on the cut plane.
    let epsilon = boundary_epsilon(bounds);
    for mesh in meshes {
        for (side, profile) in [CLAMP_TOP, CLAMP_LEFT, CLAMP_BOTTOM, CLAMP_RIGHT]
            .into_iter()
            .zip(&profiles)
        {
            if let Some(profile) = profile {
                split_boundary_edges(mesh, profile, bounds, side, epsilon);
            }
        }
        for index in 0..mesh.vertices.len() {
            for (profile_index, profile) in profiles.iter().enumerate() {
                let Some(profile) = profile.as_deref() else {
                    continue;
                };
                let side = [CLAMP_TOP, CLAMP_LEFT, CLAMP_BOTTOM, CLAMP_RIGHT][profile_index];
                if !vertex_is_on_side(mesh.vertices[index], bounds, side, epsilon) {
                    continue;
                }
                let coordinate = boundary_coordinate(mesh.vertices[index], side);
                if let Some(sample) = sample_boundary(profile, coordinate) {
                    match side {
                        CLAMP_TOP => mesh.vertices[index].y = bounds.max.y,
                        CLAMP_LEFT => mesh.vertices[index].x = bounds.min.x,
                        CLAMP_BOTTOM => mesh.vertices[index].y = bounds.min.y,
                        CLAMP_RIGHT => mesh.vertices[index].x = bounds.max.x,
                        _ => unreachable!(),
                    }
                    mesh.vertices[index].z = sample.height;
                    if let Some(normal) = mesh.normals.get_mut(index) {
                        *normal = sample.normal;
                    }
                }
            }
        }
    }
}

fn boundary_epsilon(bounds: BoundingBox) -> f32 {
    (((bounds.max.x - bounds.min.x).abs() + (bounds.max.y - bounds.min.y).abs()) * 1.0e-6)
        .max(f32::EPSILON)
}

/// Retriangulate only faces incident to the requested outer edge. Each new
/// boundary segment retains the original opposite vertex and winding.
fn split_boundary_edges(
    mesh: &mut Mesh,
    profile: &[BoundarySample],
    bounds: BoundingBox,
    side: u8,
    epsilon: f32,
) {
    if profile.is_empty()
        || !mesh
            .vertices
            .iter()
            .any(|&vertex| vertex_is_on_side(vertex, bounds, side, epsilon))
    {
        return;
    }
    let triangles = std::mem::take(&mut mesh.triangles);
    mesh.triangles.reserve(triangles.len());
    for triangle in triangles.chunks_exact(3) {
        let edge = (0..3).find(|&edge| {
            [triangle[edge], triangle[(edge + 1) % 3]]
                .into_iter()
                .all(|index| {
                    vertex_is_on_side(mesh.vertices[index as usize], bounds, side, epsilon)
                })
        });
        let Some(edge) = edge else {
            mesh.triangles.extend_from_slice(triangle);
            continue;
        };
        let from = triangle[edge];
        let to = triangle[(edge + 1) % 3];
        let opposite = triangle[(edge + 2) % 3];
        let a = mesh.vertices[from as usize];
        let b = mesh.vertices[to as usize];
        let start = boundary_coordinate(a, side);
        let end = boundary_coordinate(b, side);
        let lower = profile.partition_point(|sample| sample.coordinate <= start.min(end) + epsilon);
        let upper = profile.partition_point(|sample| sample.coordinate < start.max(end) - epsilon);
        let mut previous = from;
        for offset in 0..upper.saturating_sub(lower) {
            let sample = profile[if start < end {
                lower + offset
            } else {
                upper - 1 - offset
            }];
            let interpolation = (sample.coordinate - start) / (end - start);
            let mut position = a.lerp(b, interpolation);
            if side == CLAMP_TOP || side == CLAMP_BOTTOM {
                position.x = sample.coordinate;
            } else {
                position.y = sample.coordinate;
            }
            let index = mesh.vertices.len() as u32;
            mesh.vertices.push(position);
            if !mesh.normals.is_empty() {
                mesh.normals.push(sample.normal);
            }
            if !mesh.uv.is_empty() {
                mesh.uv
                    .push(mesh.uv[from as usize].lerp(mesh.uv[to as usize], interpolation));
            }
            mesh.triangles.extend([previous, index, opposite]);
            previous = index;
        }
        mesh.triangles.extend([previous, to, opposite]);
    }
}

fn boundary_profile(mesh: &Mesh, bounds: BoundingBox, side: u8) -> Vec<BoundarySample> {
    let epsilon = boundary_epsilon(bounds);
    let mut samples: Vec<BoundarySample> = mesh
        .vertices
        .iter()
        .enumerate()
        .filter(|(_, vertex)| vertex_is_on_side(**vertex, bounds, side, epsilon))
        .map(|(index, vertex)| BoundarySample {
            coordinate: boundary_coordinate(*vertex, side),
            height: vertex.z,
            normal: mesh.normals.get(index).copied().unwrap_or(Vec3::Z),
        })
        .collect();
    samples.sort_unstable_by(|a, b| a.coordinate.total_cmp(&b.coordinate));
    samples.dedup_by(|a, b| (a.coordinate - b.coordinate).abs() <= epsilon);
    samples
}

fn vertex_is_on_side(vertex: Vec3, bounds: BoundingBox, side: u8, epsilon: f32) -> bool {
    let difference = match side {
        CLAMP_TOP => vertex.y - bounds.max.y,
        CLAMP_LEFT => vertex.x - bounds.min.x,
        CLAMP_BOTTOM => vertex.y - bounds.min.y,
        CLAMP_RIGHT => vertex.x - bounds.max.x,
        _ => return false,
    };
    difference.abs() <= epsilon
}

fn boundary_coordinate(vertex: Vec3, side: u8) -> f32 {
    if side == CLAMP_TOP || side == CLAMP_BOTTOM {
        vertex.x
    } else {
        vertex.y
    }
}

fn sample_boundary(profile: &[BoundarySample], coordinate: f32) -> Option<BoundarySample> {
    let first = *profile.first()?;
    let upper = profile.partition_point(|sample| sample.coordinate < coordinate);
    if upper == 0 {
        return Some(first);
    }
    if upper == profile.len() {
        return profile.last().copied();
    }
    let lower = profile[upper - 1];
    let upper = profile[upper];
    let span = upper.coordinate - lower.coordinate;
    if span.abs() <= f32::EPSILON {
        return Some(lower);
    }
    let interpolation = (coordinate - lower.coordinate) / span;
    Some(BoundarySample {
        coordinate,
        height: lower.height + (upper.height - lower.height) * interpolation,
        normal: lower
            .normal
            .lerp(upper.normal, interpolation)
            .normalize_or_zero(),
    })
}

fn add_stencil_opposite(stencil: &mut NewVertexStencil, opposite: u32) {
    let count = usize::from(stencil.count);
    if count < stencil.surrounding.len() && !stencil.surrounding[..count].contains(&opposite) {
        stencil.surrounding[count] = opposite;
        stencil.count += 1;
    }
}

fn height_intersection_vertex(
    mesh: &mut Mesh,
    a: u32,
    b: u32,
    height: f32,
    canonical_boundary: bool,
    intersections: &mut HashMap<(u32, u32), u32>,
    splits: &mut Vec<EdgeSplitStencil>,
) -> u32 {
    let edge = ordered_edge(a, b);
    if let Some(&vertex) = intersections.get(&edge) {
        return vertex;
    }
    let interpolation_edge =
        height_interpolation_edge(&mesh.vertices, [edge.0, edge.1], canonical_boundary);
    let [edge_a, edge_b] = interpolation_edge.map(|vertex| vertex as usize);
    let [a_height, b_height] = [
        mesh.vertices[edge_a].z - height,
        mesh.vertices[edge_b].z - height,
    ];
    let interpolation = (a_height / (a_height - b_height)).clamp(0.0, 1.0);
    let vertex = mesh.vertices.len() as u32;
    let mut position = mesh.vertices[edge_a].lerp(mesh.vertices[edge_b], interpolation);
    position.z = height;
    mesh.vertices.push(position);
    if !mesh.uv.is_empty() {
        mesh.uv
            .push(mesh.uv[edge_a].lerp(mesh.uv[edge_b], interpolation));
    }
    splits.push(EdgeSplitStencil {
        vertex,
        edge: interpolation_edge,
        interpolation,
    });
    intersections.insert(edge, vertex);
    vertex
}

#[allow(clippy::float_cmp)] // These are exact shared domain edges, not a proximity test.
fn height_interpolation_edge(
    vertices: &[Vec3],
    edge: [u32; 2],
    canonical_boundary: bool,
) -> [u32; 2] {
    let [a, b] = [vertices[edge[0] as usize], vertices[edge[1] as usize]];
    let domain_edge =
        (a.x == b.x && (a.x == 0.0 || a.x == 1.0)) || (a.y == b.y && (a.y == 0.0 || a.y == 1.0));
    if canonical_boundary && domain_edge && a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)).is_gt() {
        [edge[1], edge[0]]
    } else {
        edge
    }
}

fn clip_triangle_to_height_side(
    mesh: &mut Mesh,
    triangle: [u32; 3],
    height: f32,
    keep_above: bool,
    canonical_boundary: bool,
    intersections: &mut HashMap<(u32, u32), u32>,
    splits: &mut Vec<EdgeSplitStencil>,
) -> Vec<u32> {
    let mut output = Vec::with_capacity(4);
    for index in 0..3 {
        let current = triangle[index];
        let next = triangle[(index + 1) % 3];
        let current_height = mesh.vertices[current as usize].z - height;
        let next_height = mesh.vertices[next as usize].z - height;
        let current_inside = if keep_above {
            current_height >= 0.0
        } else {
            current_height <= 0.0
        };
        let next_inside = if keep_above {
            next_height >= 0.0
        } else {
            next_height <= 0.0
        };
        if current_inside {
            output.push(current);
        }
        if current_inside != next_inside && current_height != 0.0 && next_height != 0.0 {
            output.push(height_intersection_vertex(
                mesh,
                current,
                next,
                height,
                canonical_boundary,
                intersections,
                splits,
            ));
        }
    }
    output.dedup();
    output
}

fn triangulate_convex_polygon(polygon: &[u32], triangles: &mut Vec<u32>) {
    for index in 1..polygon.len().saturating_sub(1) {
        let triangle = [polygon[0], polygon[index], polygon[index + 1]];
        if triangle[0] != triangle[1] && triangle[1] != triangle[2] && triangle[2] != triangle[0] {
            triangles.extend(triangle);
        }
    }
}

#[allow(clippy::float_cmp)] // Exact equality identifies vertices explicitly snapped to the plane.
fn height_plane_boundary_edges(mesh: &Mesh, height: f32) -> Vec<[u32; 2]> {
    let mut sides = HashMap::<(u32, u32), u8>::new();
    for triangle in mesh.triangles.chunks_exact(3) {
        for [a, b, opposite] in [
            [triangle[0], triangle[1], triangle[2]],
            [triangle[1], triangle[2], triangle[0]],
            [triangle[2], triangle[0], triangle[1]],
        ] {
            if mesh.vertices[a as usize].z != height || mesh.vertices[b as usize].z != height {
                continue;
            }
            let opposite_height = mesh.vertices[opposite as usize].z - height;
            let side = if opposite_height > 0.0 {
                1
            } else if opposite_height < 0.0 {
                2
            } else {
                0
            };
            *sides.entry(ordered_edge(a, b)).or_default() |= side;
        }
    }
    let mut edges = sides
        .into_iter()
        .filter_map(|((a, b), sides)| (sides == 3).then_some([a, b]))
        .collect::<Vec<_>>();
    edges.sort_unstable();
    edges
}

fn midpoint(
    a: u32,
    b: u32,
    opposite: u32,
    source: &Mesh,
    output: &mut Mesh,
    midpoints: &mut HashMap<u64, (u32, usize)>,
    new_vertices: &mut Vec<NewVertexStencil>,
) -> u32 {
    let key = packed_edge(a, b);
    if let Some(&(index, stencil)) = midpoints.get(&key) {
        add_stencil_opposite(&mut new_vertices[stencil], opposite);
        return index;
    }
    let index = output.vertices.len() as u32;
    output
        .vertices
        .push((source.vertices[a as usize] + source.vertices[b as usize]) * 0.5);
    if !source.uv.is_empty() {
        output
            .uv
            .push((source.uv[a as usize] + source.uv[b as usize]) * 0.5);
    }
    let stencil = new_vertices.len();
    new_vertices.push(NewVertexStencil {
        vertex: index,
        surrounding: [a.min(b), a.max(b), opposite, 0],
        count: 3,
    });
    midpoints.insert(key, (index, stencil));
    index
}

fn midpoint_in_place(
    a: u32,
    b: u32,
    opposite: u32,
    mesh: &mut Mesh,
    midpoints: &mut HashMap<(u32, u32), (u32, usize)>,
    added: &mut Vec<NewVertexStencil>,
) -> u32 {
    let key = ordered_edge(a, b);
    if let Some(&(index, stencil)) = midpoints.get(&key) {
        add_stencil_opposite(&mut added[stencil], opposite);
        return index;
    }
    let index = mesh.vertices.len() as u32;
    let midpoint = (mesh.vertices[a as usize] + mesh.vertices[b as usize]) * 0.5;
    let uv = (!mesh.uv.is_empty()).then(|| (mesh.uv[a as usize] + mesh.uv[b as usize]) * 0.5);
    mesh.vertices.push(midpoint);
    if let Some(uv) = uv {
        mesh.uv.push(uv);
    }
    let stencil = added.len();
    added.push(NewVertexStencil {
        vertex: index,
        surrounding: [key.0, key.1, opposite, 0],
        count: 3,
    });
    midpoints.insert(key, (index, stencil));
    index
}

fn conforming_midpoint(
    midpoint: Option<&(u32, usize)>,
    opposite: u32,
    stencils: &mut [NewVertexStencil],
) -> Option<u32> {
    let &(vertex, stencil) = midpoint?;
    add_stencil_opposite(&mut stencils[stencil], opposite);
    Some(vertex)
}

#[allow(clippy::too_many_arguments)]
fn add_conforming_triangle(
    output: &mut Vec<u32>,
    a: u32,
    b: u32,
    c: u32,
    ab: Option<u32>,
    ac: Option<u32>,
    cb: Option<u32>,
) {
    let mut add = |a, b, c| output.extend([a, b, c]);
    match (ab, ac, cb) {
        (Some(ab), Some(ac), Some(cb)) => {
            add(a, ab, ac);
            add(b, cb, ab);
            add(c, ac, cb);
            add(ab, cb, ac);
        }
        (Some(ab), Some(ac), None) => {
            add(ab, ac, a);
            add(c, ac, b);
            add(b, ac, ab);
        }
        (Some(ab), None, Some(cb)) => {
            add(a, ab, c);
            add(b, cb, ab);
            add(c, ab, cb);
        }
        (Some(ab), None, None) => {
            add(a, ab, c);
            add(b, c, ab);
        }
        (None, Some(ac), Some(cb)) => {
            add(a, cb, ac);
            add(ac, cb, c);
            add(b, cb, a);
        }
        (None, Some(ac), None) => {
            add(a, b, ac);
            add(b, c, ac);
        }
        (None, None, Some(cb)) => {
            add(a, cb, c);
            add(a, b, cb);
        }
        (None, None, None) => add(a, b, c),
    }
}

fn ordered_edge<T: Ord + Copy>(a: T, b: T) -> (T, T) {
    if a < b { (a, b) } else { (b, a) }
}

fn packed_edge(a: u32, b: u32) -> u64 {
    let (a, b) = ordered_edge(a, b);
    (u64::from(a) << 32) | u64::from(b)
}

fn triangle_at(triangles: &[u32], face: usize) -> [u32; 3] {
    let offset = face * 3;
    [
        triangles[offset],
        triangles[offset + 1],
        triangles[offset + 2],
    ]
}

fn flipped_triangles(
    vertices: &[Vec3],
    current_left: [u32; 3],
    current_right: [u32; 3],
    [a, b, c, d]: [u32; 4],
) -> Option<[[u32; 3]; 2]> {
    let current_left_area = projected_area_twice(vertices, current_left);
    let current_right_area = projected_area_twice(vertices, current_right);
    if current_left_area * current_right_area <= 0.0 {
        return None;
    }

    let current_side_c = projected_area_twice(vertices, [a, b, c]);
    let current_side_d = projected_area_twice(vertices, [a, b, d]);
    let candidate_side_a = projected_area_twice(vertices, [c, d, a]);
    let candidate_side_b = projected_area_twice(vertices, [c, d, b]);
    if current_side_c * current_side_d >= 0.0 || candidate_side_a * candidate_side_b >= 0.0 {
        return None;
    }

    let positive_winding = current_left_area > 0.0;
    let candidate_left = orient_projected_triangle(vertices, [c, d, a], positive_winding)?;
    let candidate_right = orient_projected_triangle(vertices, [d, c, b], positive_winding)?;
    let current_area = current_left_area.abs() + current_right_area.abs();
    let candidate_area = projected_area_twice(vertices, candidate_left).abs()
        + projected_area_twice(vertices, candidate_right).abs();
    if (candidate_area - current_area).abs() > current_area.max(1.0e-12) * 1.0e-6 {
        return None;
    }
    let current_quality = surface_triangle_quality(vertices, current_left)
        .min(surface_triangle_quality(vertices, current_right));
    let candidate_quality = surface_triangle_quality(vertices, candidate_left)
        .min(surface_triangle_quality(vertices, candidate_right));
    (candidate_quality > current_quality + SURFACE_QUALITY_EPSILON)
        .then_some([candidate_left, candidate_right])
}

fn repaired_foldover_triangles(
    vertices: &[Vec3],
    current_left: [u32; 3],
    current_right: [u32; 3],
    [a, b, c, d]: [u32; 4],
) -> Option<[[u32; 3]; 2]> {
    let current_left_area = projected_area_twice(vertices, current_left);
    let current_right_area = projected_area_twice(vertices, current_right);
    if current_left_area > f64::EPSILON && current_right_area > f64::EPSILON {
        return None;
    }

    let candidate_side_a = projected_area_twice(vertices, [c, d, a]);
    let candidate_side_b = projected_area_twice(vertices, [c, d, b]);
    if candidate_side_a * candidate_side_b >= 0.0 {
        return None;
    }

    let candidate_left = orient_projected_triangle(vertices, [c, d, a], true)?;
    let candidate_right = orient_projected_triangle(vertices, [d, c, b], true)?;
    (projected_area_twice(vertices, candidate_left) > f64::EPSILON
        && projected_area_twice(vertices, candidate_right) > f64::EPSILON)
        .then_some([candidate_left, candidate_right])
}

fn orient_projected_triangle(
    vertices: &[Vec3],
    mut triangle: [u32; 3],
    positive: bool,
) -> Option<[u32; 3]> {
    let area = projected_area_twice(vertices, triangle);
    if area == 0.0 || !area.is_finite() {
        return None;
    }
    if (area > 0.0) != positive {
        triangle.swap(1, 2);
    }
    Some(triangle)
}

pub(crate) fn projected_area_twice(vertices: &[Vec3], triangle: [u32; 3]) -> f64 {
    // Promote before subtraction: thin coastal faces can lose their signed
    // area if the edge vectors are rounded in f32 first.
    let [a, b, c] = triangle.map(|vertex| vertices[vertex as usize].truncate().as_dvec2());
    (b - a).perp_dot(c - a)
}

fn surface_triangle_quality(vertices: &[Vec3], triangle: [u32; 3]) -> f32 {
    let [a, b, c] = triangle.map(|vertex| vertices[vertex as usize]);
    let [ab, bc, ca] = [b - a, c - b, a - c];
    let squared_edge_sum = ab.length_squared() + bc.length_squared() + ca.length_squared();
    if squared_edge_sum <= f32::EPSILON || !squared_edge_sum.is_finite() {
        return 0.0;
    }
    (2.0 * 3.0_f32.sqrt() * ab.cross(c - a).length() / squared_edge_sum).clamp(0.0, 1.0)
}

fn orient_triangle(mut triangle: [usize; 3], points: &[Vec2]) -> [usize; 3] {
    if triangle_area_2d(
        points[triangle[0]],
        points[triangle[1]],
        points[triangle[2]],
    ) < 0.0
    {
        triangle.swap(0, 1);
    }
    triangle
}

fn triangle_area_2d(a: Vec2, b: Vec2, c: Vec2) -> f32 {
    (b.x - a.x).mul_add(c.y - a.y, -((b.y - a.y) * (c.x - a.x)))
}

fn circumcircle_contains(a: Vec2, b: Vec2, c: Vec2, point: Vec2) -> bool {
    let denominator = 2.0
        * (a.x
            .mul_add(b.y - c.y, b.x.mul_add(c.y - a.y, c.x * (a.y - b.y))));
    if denominator.abs() <= f32::EPSILON {
        return false;
    }
    let aa = a.length_squared();
    let bb = b.length_squared();
    let cc = c.length_squared();
    let centre = Vec2::new(
        aa.mul_add(b.y - c.y, bb.mul_add(c.y - a.y, cc * (a.y - b.y))) / denominator,
        aa.mul_add(c.x - b.x, bb.mul_add(a.x - c.x, cc * (b.x - a.x))) / denominator,
    );
    let radius_squared = (centre - a).length_squared();
    (centre - point).length_squared() <= radius_squared + 1.0e-6
}

#[cfg(test)]
mod tests {
    use super::{
        CLAMP_BOTTOM, CLAMP_LEFT, CLAMP_RIGHT, CLAMP_TOP, Mesh, interpolate_triangle, ordered_edge,
        projected_area_twice,
    };
    use crate::{BoundingBox, Island, IslandOptions, Vec2, Vec3};

    fn mesh_contains_edge(mesh: &Mesh, a: u32, b: u32) -> bool {
        let edge = ordered_edge(a, b);
        mesh.triangles.chunks_exact(3).any(|triangle| {
            [
                (triangle[0], triangle[1]),
                (triangle[1], triangle[2]),
                (triangle[2], triangle[0]),
            ]
            .into_iter()
            .any(|(a, b)| ordered_edge(a, b) == edge)
        })
    }

    #[test]
    fn projected_collinear_triangle_interpolation_remains_finite() {
        let positions = [
            Vec3::new(0.0, 0.0, -0.01),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.03),
        ];
        let normals = [Vec3::Z; 3];
        let uv = Some([Vec2::ZERO, Vec2::X, Vec2::new(2.0, 0.0)]);

        let (position, normal, uv) =
            interpolate_triangle(Vec2::new(0.5, 0.0), positions, normals, uv);

        assert!(position.is_finite());
        assert!(normal.is_finite());
        assert!(uv.unwrap().is_finite());
        assert_eq!(position.truncate(), Vec2::new(0.5, 0.0));
    }

    #[test]
    #[ignore = "full-resolution runtime scene regression"]
    fn sandbox_seed_lod1_streaming_tile_is_finite() {
        const VISIBLE_PROJECTED_AREA_TWICE: f64 = 1.0e-10;

        let island = Island::generate(
            1924,
            IslandOptions {
                max_height: 0.1,
                water_ratio: 0.8,
                slope_multiplier: 1.01,
                coastal_slope_multiplier: 0.51,
                hydraulic_erosion_strength: 8.0,
                hydraulic_deposition_strength: 1.5,
                hydraulic_deposition_slope_degrees: 12.0,
                river_source_catchment_hectares: 0.05,
                river_source_steep_catchment_multiplier: 4.0,
                river_source_elevation_boost: 16.0,
                river_source_width_metres: 1.0,
                river_maximum_width_metres: 4.0,
                river_source_depth_metres: 0.2,
                river_maximum_depth_metres: 0.8,
                ..IslandOptions::default()
            },
        )
        .unwrap();
        let lod0 = island.lod(0).unwrap();
        let dry_land_foldovers = lod0
            .triangles
            .chunks_exact(3)
            .filter(|triangle| {
                projected_area_twice(&lod0.vertices, [triangle[0], triangle[1], triangle[2]])
                    < -VISIBLE_PROJECTED_AREA_TWICE
                    && triangle.iter().all(|&vertex| {
                        lod0.vertices[vertex as usize].z > 0.05 / crate::ISLAND_WORLD_METRES
                    })
            })
            .count();
        assert_eq!(
            dry_land_foldovers, 0,
            "seed 1924 retained a visible projected foldover above the shoreline wall"
        );
        let bounds = BoundingBox::new(
            Vec3::new(1.0 / 8.0, 4.0 / 8.0, f32::MIN),
            Vec3::new(2.0 / 8.0, 5.0 / 8.0, f32::MAX),
        );
        let tiles = island.render_mesh_grid(1, bounds, 8, 0).unwrap();
        let mesh = &tiles[39];

        assert!(mesh.vertices.iter().all(|vertex| vertex.is_finite()));
        assert!(mesh.normals.iter().all(|normal| normal.is_finite()));
    }

    #[test]
    #[ignore = "full-resolution runtime scene regression"]
    #[allow(clippy::too_many_lines)]
    fn sandbox_seed_converging_waterfalls_do_not_create_water_towers() {
        let island = Island::generate(
            1924,
            IslandOptions {
                max_height: 0.1,
                water_ratio: 0.8,
                slope_multiplier: 1.01,
                coastal_slope_multiplier: 0.51,
                hydraulic_erosion_strength: 8.0,
                hydraulic_deposition_strength: 1.5,
                hydraulic_deposition_slope_degrees: 12.0,
                river_source_catchment_hectares: 0.05,
                river_source_steep_catchment_multiplier: 1.5,
                river_source_elevation_boost: 16.0,
                river_source_width_metres: 1.0,
                river_maximum_width_metres: 4.0,
                river_source_depth_metres: 0.2,
                river_maximum_depth_metres: 0.8,
                ..IslandOptions::default()
            },
        )
        .unwrap();
        let failure = Vec2::new(0.5085, 0.3418);
        let river_mesh = island.river_mesh();
        let maximum_local_span = river_mesh
            .triangles
            .chunks_exact(3)
            .filter_map(|triangle| {
                let vertices = [
                    river_mesh.vertices[triangle[0] as usize],
                    river_mesh.vertices[triangle[1] as usize],
                    river_mesh.vertices[triangle[2] as usize],
                ];
                vertices
                    .iter()
                    .any(|vertex| vertex.truncate().distance(failure) < 0.01)
                    .then(|| {
                        let minimum = vertices
                            .iter()
                            .map(|vertex| vertex.z)
                            .fold(f32::INFINITY, f32::min);
                        let maximum = vertices
                            .iter()
                            .map(|vertex| vertex.z)
                            .fold(f32::NEG_INFINITY, f32::max);
                        maximum - minimum
                    })
            })
            .reduce(f32::max)
            .expect("expected river geometry around the converging-waterfall regression site");

        assert!(
            maximum_local_span <= 20.0 / crate::ISLAND_WORLD_METRES,
            "converging rivers produced a {:.2} metre water face",
            maximum_local_span * crate::ISLAND_WORLD_METRES,
        );

        let uv_failure = Vec2::new(0.5085, 0.3369);
        let maximum_local_v_span = river_mesh
            .triangles
            .chunks_exact(3)
            .filter_map(|triangle| {
                let positions = [
                    river_mesh.vertices[triangle[0] as usize],
                    river_mesh.vertices[triangle[1] as usize],
                    river_mesh.vertices[triangle[2] as usize],
                ];
                positions
                    .iter()
                    .any(|position| position.truncate().distance(uv_failure) < 0.005)
                    .then(|| {
                        let uv = [
                            river_mesh.uv[triangle[0] as usize].y,
                            river_mesh.uv[triangle[1] as usize].y,
                            river_mesh.uv[triangle[2] as usize].y,
                        ];
                        uv.into_iter().fold(f32::NEG_INFINITY, f32::max)
                            - uv.into_iter().fold(f32::INFINITY, f32::min)
                    })
            })
            .reduce(f32::max)
            .expect("expected river geometry around the confluence UV regression site");
        assert!(
            maximum_local_v_span <= 5.0 / crate::ISLAND_WORLD_METRES,
            "converging rivers produced a {:.2} metre V discontinuity",
            maximum_local_v_span * crate::ISLAND_WORLD_METRES,
        );

        let (maximum_steep_stretch, maximum_uphill_advance) = river_mesh
            .triangles
            .chunks_exact(3)
            .filter_map(|triangle| {
                let positions = [
                    river_mesh.vertices[triangle[0] as usize],
                    river_mesh.vertices[triangle[1] as usize],
                    river_mesh.vertices[triangle[2] as usize],
                ];
                let downstream = [
                    river_mesh.uv[triangle[0] as usize].y,
                    river_mesh.uv[triangle[1] as usize].y,
                    river_mesh.uv[triangle[2] as usize].y,
                ];
                let highest = (0..3)
                    .max_by(|&left, &right| positions[left].z.total_cmp(&positions[right].z))?;
                let lowest = (0..3)
                    .min_by(|&left, &right| positions[left].z.total_cmp(&positions[right].z))?;
                let height_span = positions[highest].z - positions[lowest].z;
                if height_span < 2.0 / crate::ISLAND_WORLD_METRES {
                    return None;
                }
                let surface_span = [(0, 1), (1, 2), (2, 0)]
                    .into_iter()
                    .map(|(a, b)| positions[a].distance(positions[b]))
                    .fold(0.0_f32, f32::max);
                let downstream_span = downstream.into_iter().fold(f32::NEG_INFINITY, f32::max)
                    - downstream.into_iter().fold(f32::INFINITY, f32::min);
                let stretch = downstream_span / surface_span.max(f32::EPSILON);
                let uphill_advance = (downstream[highest] - downstream[lowest]).max(0.0);
                Some((stretch, uphill_advance))
            })
            .fold((0.0_f32, 0.0_f32), |maximum, candidate| {
                (maximum.0.max(candidate.0), maximum.1.max(candidate.1))
            });
        assert!(
            maximum_steep_stretch <= 3.0,
            "steep river UVs stretch {maximum_steep_stretch:.2} times farther than their surface triangle",
        );
        assert!(
            maximum_uphill_advance <= 2.0 / crate::ISLAND_WORLD_METRES,
            "steep river UVs advance {:.2} metres uphill",
            maximum_uphill_advance * crate::ISLAND_WORLD_METRES,
        );
    }

    #[test]
    fn delaunay_covers_square_with_irregular_faces() {
        let points = [
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(1.0, 1.0),
            Vec2::new(0.0, 1.0),
            Vec2::new(0.23, 0.34),
            Vec2::new(0.71, 0.28),
            Vec2::new(0.62, 0.79),
        ];
        let mesh = Mesh::delaunay(&points);
        assert!((mesh.surface_area_xy() - 1.0).abs() < 1.0e-5);
        assert_eq!(mesh.perimeter_vertices().len(), 4);
        assert!(mesh.triangles.len() >= 24);
    }

    #[test]
    fn tessellation_shares_edge_midpoints() {
        let mesh = Mesh::delaunay(&[
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(1.0, 1.0),
            Vec2::new(0.0, 1.0),
        ]);
        let tessellated = mesh.tessellated();
        assert_eq!(tessellated.triangles.len(), mesh.triangles.len() * 4);
        assert_eq!(tessellated.vertices.len(), 9);
    }

    #[test]
    fn height_plane_constraint_reuses_crossings_and_builds_contour_edges() {
        let mut mesh = Mesh {
            vertices: vec![
                Vec3::new(-1.0, -1.0, -1.0),
                Vec3::new(1.0, -1.0, -1.0),
                Vec3::new(1.0, 1.0, -1.0),
                Vec3::new(-1.0, 1.0, -1.0),
                Vec3::new(0.0, 0.0, 1.0),
            ],
            normals: Vec::new(),
            triangles: vec![0, 1, 4, 1, 2, 4, 2, 3, 4, 3, 0, 4],
            uv: Vec::new(),
        };

        let constrained = mesh.constrain_height_plane(0.0);

        assert_eq!(constrained.splits.len(), 4);
        assert_eq!(constrained.edges.len(), 4);
        assert!(
            constrained
                .splits
                .iter()
                .all(|split| mesh.vertices[split.vertex as usize].z == 0.0)
        );
        assert!(
            constrained
                .edges
                .iter()
                .all(|&[a, b]| mesh_contains_edge(&mesh, a, b))
        );
        assert!(mesh.triangles.chunks_exact(3).all(|triangle| {
            let heights = [
                mesh.vertices[triangle[0] as usize].z,
                mesh.vertices[triangle[1] as usize].z,
                mesh.vertices[triangle[2] as usize].z,
            ];
            !(heights.iter().any(|height| *height > 0.0)
                && heights.iter().any(|height| *height < 0.0))
        }));
    }

    #[test]
    fn coastal_height_crossings_ignore_vertex_ids_and_keep_attribute_stencils_oriented() {
        let mut expected = None;
        for axis in [0, 1] {
            for boundary in [0.0, 1.0] {
                for reverse in [false, true] {
                    let point = |along, height| {
                        if axis == 0 {
                            Vec3::new(boundary, along, height)
                        } else {
                            Vec3::new(along, boundary, height)
                        }
                    };
                    let mut vertices = vec![
                        point(0.111_111_11, 0.014_782_693),
                        point(0.222_222_22, -0.003_573_773_7),
                        Vec3::new(0.5, 0.5, 0.02),
                    ];
                    let mut uv = vec![Vec2::new(2.0, 3.0), Vec2::new(7.0, 11.0), Vec2::ZERO];
                    if reverse {
                        vertices.swap(0, 1);
                        uv.swap(0, 1);
                    }
                    let area = (vertices[1] - vertices[0])
                        .truncate()
                        .perp_dot((vertices[2] - vertices[0]).truncate());
                    let mut mesh = Mesh {
                        vertices,
                        uv,
                        triangles: if area > 0.0 {
                            vec![0, 1, 2]
                        } else {
                            vec![0, 2, 1]
                        },
                        ..Mesh::default()
                    };
                    let constrained = mesh.constrain_coastal_height_plane(0.0);
                    let split = constrained
                        .splits
                        .iter()
                        .find(|split| split.edge.iter().all(|&vertex| vertex < 2))
                        .unwrap();
                    let [a, b] = split.edge.map(|index| index as usize);
                    assert!(mesh.vertices[a][1 - axis] < mesh.vertices[b][1 - axis]);
                    let vertex = split.vertex as usize;
                    assert_eq!(
                        mesh.uv[vertex],
                        mesh.uv[a].lerp(mesh.uv[b], split.interpolation)
                    );
                    let sample = (mesh.vertices[vertex][1 - axis].to_bits(), mesh.uv[vertex]);
                    if let Some(expected) = expected {
                        assert_eq!(
                            sample, expected,
                            "axis {axis}, side {boundary}, reverse {reverse}"
                        );
                    } else {
                        expected = Some(sample);
                    }
                    assert_eq!(mesh.projected_foldover_count(), 0);
                }
            }
        }
    }

    #[test]
    fn render_floor_crossings_match_on_every_domain_edge_with_opposite_vertex_ids() {
        let floor = crate::terrain::TERRAIN_RENDER_FLOOR;
        let mut expected = None;
        for axis in [0, 1] {
            for boundary in [0.0, 1.0] {
                for reverse in [false, true] {
                    let point = |along, height| {
                        if axis == 0 {
                            Vec3::new(boundary, along, height)
                        } else {
                            Vec3::new(along, boundary, height)
                        }
                    };
                    let mut vertices = vec![
                        point(0.111_111_11, floor + 0.014_782_693),
                        point(0.222_222_22, floor - 0.003_573_773_7),
                        Vec3::new(0.5, 0.5, 0.02),
                    ];
                    let mut uv = vec![Vec2::new(2.0, 3.0), Vec2::new(7.0, 11.0), Vec2::ZERO];
                    let mut normals = vec![Vec3::X, Vec3::Y, Vec3::Z];
                    if reverse {
                        vertices.swap(0, 1);
                        uv.swap(0, 1);
                        normals.swap(0, 1);
                    }
                    let area = (vertices[1] - vertices[0])
                        .truncate()
                        .perp_dot((vertices[2] - vertices[0]).truncate());
                    let mesh = Mesh {
                        vertices,
                        uv,
                        normals,
                        triangles: if area > 0.0 {
                            vec![0, 1, 2]
                        } else {
                            vec![0, 2, 1]
                        },
                    }
                    .clipped_above(floor);
                    let vertex = mesh
                        .vertices
                        .iter()
                        .position(|point| {
                            point[axis].to_bits() == boundary.to_bits()
                                && point.z.to_bits() == floor.to_bits()
                        })
                        .unwrap();
                    let sample = (
                        mesh.vertices[vertex][1 - axis].to_bits(),
                        mesh.uv[vertex],
                        mesh.normals[vertex],
                    );
                    if let Some(expected) = expected {
                        assert_eq!(
                            sample, expected,
                            "axis {axis}, side {boundary}, reverse {reverse}"
                        );
                    } else {
                        expected = Some(sample);
                    }
                    assert_eq!(mesh.projected_foldover_count(), 0);
                }
            }
        }
    }

    #[test]
    fn tessellation_stencils_reference_only_the_old_generation() {
        let mesh = Mesh::delaunay(&[
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(1.0, 1.0),
            Vec2::new(0.0, 1.0),
        ]);
        let old_vertex_count = mesh.vertices.len();
        let result = mesh.tessellated_faces_attributed(|_| true);

        assert_eq!(result.new_vertices.len(), 5);
        assert!(result.new_vertices.iter().any(|stencil| stencil.count == 4));
        assert!(result.new_vertices.iter().any(|stencil| stencil.count == 3));
        for (offset, stencil) in result.new_vertices.iter().enumerate() {
            let count = usize::from(stencil.count);
            assert_eq!(stencil.vertex as usize, old_vertex_count + offset);
            assert!(
                stencil.surrounding[..count]
                    .iter()
                    .all(|&vertex| (vertex as usize) < old_vertex_count)
            );
            let mut unique = stencil.surrounding[..count].to_vec();
            unique.sort_unstable();
            unique.dedup();
            assert_eq!(unique.len(), count);
        }
    }

    #[test]
    fn surface_edge_flips_improve_a_poor_3d_diagonal() {
        let mut mesh = Mesh {
            vertices: vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(2.0, 0.0, 0.0),
                Vec3::new(2.0, 1.0, 8.0),
                Vec3::new(0.0, 1.0, 0.0),
            ],
            triangles: vec![0, 1, 2, 0, 2, 3],
            ..Mesh::default()
        };
        let projected_area = mesh.surface_area_xy();
        let triangle_count = mesh.triangles.len();

        let flips = mesh.optimize_surface_triangulation();

        assert_eq!(flips, 1);
        assert_eq!(mesh.triangles.len(), triangle_count);
        assert!((mesh.surface_area_xy() - projected_area).abs() < 1.0e-6);
        assert!(!mesh_contains_edge(&mesh, 0, 2));
        assert!(mesh_contains_edge(&mesh, 1, 3));
        assert!(mesh.triangles.chunks_exact(3).all(|triangle| {
            projected_area_twice(&mesh.vertices, [triangle[0], triangle[1], triangle[2]]) > 0.0
        }));
    }

    #[test]
    fn projected_foldover_repair_replaces_an_invalid_diagonal() {
        let mut mesh = Mesh {
            vertices: vec![
                Vec3::new(0.0, -1.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(1.0, 1.0, 0.0),
                Vec3::new(2.0, 0.0, 0.0),
            ],
            triangles: vec![0, 1, 2, 0, 2, 3],
            ..Mesh::default()
        };

        assert_eq!(mesh.projected_foldover_count(), 1);
        let repairs = mesh.repair_projected_foldovers_preserving(|_, _| false);

        assert_eq!(repairs, 1);
        assert_eq!(mesh.projected_foldover_count(), 0);
        assert!(!mesh_contains_edge(&mesh, 0, 2));
        assert!(mesh_contains_edge(&mesh, 1, 3));
    }

    #[test]
    fn projected_foldover_repair_retains_a_protected_diagonal() {
        let mut mesh = Mesh {
            vertices: vec![
                Vec3::new(0.0, -1.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(1.0, 1.0, 0.0),
                Vec3::new(2.0, 0.0, 0.0),
            ],
            triangles: vec![0, 1, 2, 0, 2, 3],
            ..Mesh::default()
        };

        let repairs =
            mesh.repair_projected_foldovers_preserving(|a, b| ordered_edge(a, b) == (0, 2));

        assert_eq!(repairs, 0);
        assert_eq!(mesh.projected_foldover_count(), 1);
        assert!(mesh_contains_edge(&mesh, 0, 2));
    }

    #[test]
    fn surface_edge_flips_retain_protected_features() {
        let mut mesh = Mesh {
            vertices: vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(2.0, 0.0, 0.0),
                Vec3::new(2.0, 1.0, 8.0),
                Vec3::new(0.0, 1.0, 0.0),
            ],
            triangles: vec![0, 1, 2, 0, 2, 3],
            ..Mesh::default()
        };

        let flips =
            mesh.optimize_surface_triangulation_preserving(|a, b| ordered_edge(a, b) == (0, 2));

        assert_eq!(flips, 0);
        assert!(mesh_contains_edge(&mesh, 0, 2));
        assert!(!mesh_contains_edge(&mesh, 1, 3));
    }

    #[test]
    fn grid_slicing_populates_every_touched_cell_in_one_partition() {
        let points: Vec<Vec2> = (0..=4)
            .flat_map(|y| (0..=4).map(move |x| Vec2::new(x as f32 * 0.25, y as f32 * 0.25)))
            .collect();
        let mut mesh = Mesh::delaunay(&points);
        mesh.calculate_normals();

        let tiles = mesh.sliced_grid(BoundingBox::default(), 2);

        assert_eq!(tiles.len(), 4);
        assert!(tiles.iter().all(|tile| !tile.triangles.is_empty()));
        assert!(tiles.iter().all(|tile| {
            tile.triangles
                .iter()
                .all(|&index| (index as usize) < tile.vertices.len())
        }));
        assert!(
            tiles
                .iter()
                .flat_map(|tile| &tile.vertices)
                .any(|vertex| { *vertex == Vec3::new(0.5, 0.5, 0.0) })
        );
    }

    #[test]
    fn height_clipping_compacts_deep_vertices_and_splits_crossing_faces() {
        let mesh = Mesh {
            vertices: vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, -0.01),
                Vec3::new(1.0, 1.0, -0.01),
                Vec3::new(0.0, 1.0, 0.0),
            ],
            normals: vec![Vec3::Z; 4],
            triangles: vec![0, 1, 2, 0, 2, 3],
            uv: vec![Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y],
        };

        let clipped = mesh.clipped_above(-0.0025);

        assert_eq!(clipped.vertices.len(), 5);
        assert_eq!(clipped.normals.len(), clipped.vertices.len());
        assert_eq!(clipped.uv.len(), clipped.vertices.len());
        assert_eq!(clipped.triangles.len(), 9);
        assert!(clipped.vertices.iter().all(|vertex| vertex.z >= -0.0025));
        assert!(
            clipped
                .vertices
                .iter()
                .any(|vertex| (vertex.z + 0.0025).abs() < f32::EPSILON)
        );
        assert!(
            clipped
                .triangles
                .iter()
                .all(|&vertex| (vertex as usize) < clipped.vertices.len())
        );
        let mut used = vec![false; clipped.vertices.len()];
        for &vertex in &clipped.triangles {
            used[vertex as usize] = true;
        }
        assert!(used.into_iter().all(std::convert::identity));
    }

    #[test]
    fn height_clipping_does_not_reuse_an_almost_coplanar_vertex_below_the_plane() {
        let mesh = Mesh {
            vertices: vec![
                Vec3::new(0.0, 0.0, -f32::EPSILON * 0.25),
                Vec3::new(1.0, 0.0, 0.1),
                Vec3::new(0.0, 1.0, 0.1),
            ],
            triangles: vec![0, 1, 2],
            ..Mesh::default()
        };

        let clipped = mesh.clipped_above(0.0);

        assert!(clipped.vertices.iter().all(|vertex| vertex.z >= 0.0));
        assert!(
            clipped
                .vertices
                .iter()
                .any(|vertex| vertex.z.to_bits() == 0.0_f32.to_bits())
        );
    }

    #[test]
    fn grid_slicing_produces_identical_sibling_boundaries() {
        let points: Vec<Vec2> = (0..=3)
            .flat_map(|y| (0..=3).map(move |x| Vec2::new(x as f32 / 3.0, y as f32 / 3.0)))
            .collect();
        let mut mesh = Mesh::delaunay(&points);
        for vertex in &mut mesh.vertices {
            vertex.z = vertex.x + vertex.y;
        }
        mesh.calculate_normals();

        let tiles = mesh.sliced_grid(BoundingBox::default(), 2);
        let edge = |tile: &Mesh| {
            let mut points: Vec<(u32, u32)> = tile
                .vertices
                .iter()
                .filter(|vertex| (vertex.x - 0.5).abs() < 1.0e-6 && vertex.y <= 0.5)
                .map(|vertex| (vertex.y.to_bits(), vertex.z.to_bits()))
                .collect();
            points.sort_unstable();
            points.dedup();
            points
        };

        assert_eq!(edge(&tiles[0]), edge(&tiles[1]));
        assert!(tiles[0].vertices.iter().all(|vertex| vertex.x <= 0.5));
        assert!(tiles[1].vertices.iter().all(|vertex| vertex.x >= 0.5));
    }

    #[test]
    fn grid_slicing_preserves_non_positional_uv_at_grid_corners() {
        let points: Vec<Vec2> = (0..=3)
            .flat_map(|y| (0..=3).map(move |x| Vec2::new(x as f32 / 3.0, y as f32 / 3.0)))
            .collect();
        let mut mesh = Mesh::delaunay(&points);
        mesh.uv.fill(Vec2::new(0.6, -0.8));
        mesh.calculate_normals();

        let tiles = mesh.sliced_grid(BoundingBox::default(), 2);

        assert!(
            tiles
                .iter()
                .all(|tile| tile.uv.len() == tile.vertices.len())
        );
        assert!(
            tiles
                .iter()
                .flat_map(|tile| &tile.uv)
                .all(|uv| uv.distance(Vec2::new(0.6, -0.8)) < 1.0e-6)
        );
    }

    #[test]
    fn clamped_grid_outer_edges_follow_the_coarser_mesh() {
        let points: Vec<Vec2> = (0..=2)
            .flat_map(|y| (0..=2).map(move |x| Vec2::new(x as f32 * 0.5, y as f32 * 0.5)))
            .collect();
        let mut coarse = Mesh::delaunay(&points);
        for vertex in &mut coarse.vertices {
            vertex.z = vertex.x + vertex.y;
        }
        coarse.calculate_normals();
        let mut fine = coarse.tessellated();
        for vertex in &mut fine.vertices {
            vertex.z += 1.0;
        }
        fine.calculate_normals();

        let tiles = fine.sliced_grid_clamped(
            BoundingBox::default(),
            2,
            &coarse,
            CLAMP_TOP | CLAMP_LEFT | CLAMP_BOTTOM | CLAMP_RIGHT,
        );

        assert!(tiles.iter().flat_map(|tile| &tile.vertices).all(|vertex| {
            let outer = vertex.x.abs() < 1.0e-6
                || (vertex.x - 1.0).abs() < 1.0e-6
                || vertex.y.abs() < 1.0e-6
                || (vertex.y - 1.0).abs() < 1.0e-6;
            !outer || (vertex.z - vertex.x - vertex.y).abs() < 1.0e-5
        }));
        assert!(tiles.iter().flat_map(|tile| &tile.vertices).any(|vertex| {
            vertex.x > 0.0
                && vertex.x < 1.0
                && vertex.y > 0.0
                && vertex.y < 1.0
                && (vertex.z - vertex.x - vertex.y - 1.0).abs() < 1.0e-5
        }));
    }

    #[test]
    fn perimeter_matches_edge_incidence_for_degenerate_and_non_manifold_faces() {
        // Every three-face combination over three vertices, plus an isolated
        // vertex: includes reversed/duplicate faces, self-edges and >2 uses.
        for encoded in 0..3_usize.pow(9) {
            let mut remaining = encoded;
            let triangles = (0..9)
                .map(|_| {
                    let vertex = (remaining % 3) as u32;
                    remaining /= 3;
                    vertex
                })
                .collect();
            let mesh = Mesh {
                vertices: vec![Vec3::ZERO; 4],
                triangles,
                ..Mesh::default()
            };
            assert_eq!(mesh.perimeter_mask(), reference_perimeter(&mesh));
        }
    }

    #[test]
    fn perimeter_preserves_holes_disconnected_parts_and_empty_meshes() {
        let mesh = Mesh {
            vertices: vec![Vec3::ZERO; 12],
            // Ring around a four-vertex hole, a disconnected triangle, then an
            // isolated vertex. Positions are irrelevant to edge incidence.
            triangles: vec![
                0, 1, 5, 0, 5, 4, 1, 2, 6, 1, 6, 5, 2, 3, 7, 2, 7, 6, 3, 0, 4, 3, 4, 7, 8, 9, 10,
            ],
            ..Mesh::default()
        };
        let expected: Vec<bool> = (0..12).map(|vertex| vertex < 11).collect();
        assert_eq!(mesh.perimeter_mask(), expected);
        assert_eq!(mesh.perimeter_mask(), reference_perimeter(&mesh));
        assert!(Mesh::default().perimeter_mask().is_empty());
        let isolated = Mesh {
            vertices: vec![Vec3::ZERO; 5],
            ..Mesh::default()
        };
        assert_eq!(isolated.perimeter_mask(), vec![false; 5]);
    }

    fn reference_perimeter(mesh: &Mesh) -> Vec<bool> {
        let mut incidence = std::collections::BTreeMap::new();
        for face in mesh.triangles.chunks_exact(3) {
            for (a, b) in [(face[0], face[1]), (face[1], face[2]), (face[2], face[0])] {
                *incidence.entry((a.min(b), a.max(b))).or_insert(0) += 1;
            }
        }
        let mut perimeter = vec![false; mesh.vertices.len()];
        for ((a, b), count) in incidence {
            if count == 1 {
                perimeter[a as usize] = true;
                perimeter[b as usize] = true;
            }
        }
        perimeter
    }

    #[test]
    fn compact_adjacency_is_sorted_unique_and_symmetric() {
        let mesh = Mesh::delaunay(&[
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(1.0, 1.0),
            Vec2::new(0.0, 1.0),
            Vec2::new(0.4, 0.6),
        ]);
        let adjacency = mesh.adjacency();
        assert_eq!(adjacency.len(), mesh.vertices.len());
        for (vertex, neighbours) in adjacency.iter().enumerate() {
            assert!(neighbours.windows(2).all(|pair| pair[0] < pair[1]));
            assert!(
                neighbours
                    .iter()
                    .all(|&neighbour| adjacency[neighbour].binary_search(&vertex).is_ok())
            );
        }
    }

    #[test]
    fn selective_tessellation_stitches_unsplit_neighbours() {
        let mesh = Mesh {
            vertices: vec![
                crate::Vec3::new(0.0, 0.0, 0.0),
                crate::Vec3::new(1.0, 0.0, 1.0),
                crate::Vec3::new(1.0, 1.0, 0.0),
                crate::Vec3::new(0.0, 1.0, 0.0),
            ],
            normals: vec![crate::Vec3::new(0.0, 0.0, 1.0); 4],
            triangles: vec![0, 1, 2, 0, 2, 3],
            uv: Vec::new(),
        };
        let detailed = mesh.tessellated_where(|vertices| {
            vertices.iter().any(|vertex| {
                (vertex.x - 1.0).abs() < f32::EPSILON && vertex.y.abs() < f32::EPSILON
            })
        });
        assert_eq!(detailed.vertices.len(), 7);
        assert_eq!(detailed.triangles.len(), 18);
        assert!((detailed.surface_area_xy() - 1.0).abs() < 1.0e-6);
    }

    #[test]
    fn displacement_tessellation_refines_a_local_feature_only() {
        let feature_mesh = |scale: f32| {
            let mut mesh = Mesh {
                vertices: [
                    (-1.0, -1.0, 0.0),
                    (1.0, -1.0, 0.0),
                    (1.0, 1.0, 0.0),
                    (-1.0, 1.0, 0.0),
                    (0.0, 0.0, 0.8),
                    (3.0, 0.0, 0.0),
                    (4.0, 0.0, 0.0),
                    (3.0, 1.0, 0.0),
                ]
                .into_iter()
                .map(|(x, y, z)| Vec3::new(x, y, z) * scale)
                .collect(),
                normals: Vec::new(),
                triangles: vec![0, 1, 4, 1, 2, 4, 2, 3, 4, 3, 0, 4, 5, 6, 7],
                uv: Vec::new(),
            };
            mesh.calculate_normals();
            mesh
        };

        let mesh = feature_mesh(1.0);
        let detailed = mesh.tessellated_displaced(0.1);
        let scaled = feature_mesh(10.0).tessellated_displaced(0.1);

        assert_eq!(detailed.triangles.len() / 3, 17);
        assert_eq!(detailed.triangles.len(), scaled.triangles.len());
        assert!(detailed.triangles.len() < mesh.triangles.len() * 4);
    }

    #[test]
    fn displacement_tessellation_leaves_an_inclined_plane_flat() {
        let mut mesh = Mesh {
            vertices: vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.2),
                Vec3::new(1.0, 1.0, 0.2),
                Vec3::new(0.0, 1.0, 0.0),
            ],
            normals: Vec::new(),
            triangles: vec![0, 1, 2, 0, 2, 3],
            uv: Vec::new(),
        };
        mesh.calculate_normals();

        let detailed = mesh.tessellated_displaced(1.0e-4);

        assert_eq!(detailed.vertices, mesh.vertices);
        assert_eq!(detailed.triangles, mesh.triangles);
    }

    #[test]
    fn smoothing_moves_interior_but_preserves_perimeter() {
        let mut mesh = Mesh {
            vertices: vec![
                crate::Vec3::new(0.0, 0.0, 0.0),
                crate::Vec3::new(1.0, 0.0, 0.0),
                crate::Vec3::new(1.0, 1.0, 0.0),
                crate::Vec3::new(0.0, 1.0, 0.0),
                crate::Vec3::new(0.6, 0.6, 1.0),
            ],
            normals: Vec::new(),
            triangles: vec![0, 1, 4, 1, 2, 4, 2, 3, 4, 3, 0, 4],
            uv: Vec::new(),
        };
        let perimeter = mesh.vertices[..4].to_vec();
        mesh.smooth();
        assert_eq!(&mesh.vertices[..4], perimeter);
        assert!((mesh.vertices[4].x - 0.52).abs() < 1.0e-6);
        assert!((mesh.vertices[4].y - 0.52).abs() < 1.0e-6);
        assert!((mesh.vertices[4].z - 0.2).abs() < 1.0e-6);
    }
}
