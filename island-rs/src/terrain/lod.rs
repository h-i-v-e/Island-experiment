use std::collections::HashSet;

use meshopt::{SimplifyOptions, simplify_with_attributes_and_locks_decoder};

use super::{Mesh, TriangleIndex, Vec2, Vec3};

const NORMAL_ATTRIBUTE_WEIGHT: f32 = 0.1;
const PAVEMENT_ATTRIBUTE_WEIGHT: f32 = 0.1;
const MAXIMUM_SIMPLIFICATION_ERROR: f32 = 1.0;
const MAXIMUM_GRADED_LOD_ERROR_METRES: f32 = 2.0;
const WATER_LOD1_ERROR_METRES: f32 = 0.5;
const WATER_LOD2_ERROR_METRES: f32 = 0.75;

type LockFeatures<'a> = dyn Fn(&Mesh, &mut [bool]) + 'a;

/// Rebuilds both coarser render meshes from the finished LOD0 surface.
///
/// The previous staged meshes still determine the established triangle budgets,
/// but none of their positions survive into the rendered LODs. LOD2 is reduced
/// from LOD1 so every coarser vertex is also present in the next finer mesh.
/// Perimeter constraints outrank target budgets: a tiny mesh may retain more
/// triangles when the requested count cannot represent all locked edge samples.
pub(super) fn regenerate_lods(
    lod0: &mut Mesh,
    lod1: &mut Mesh,
    lod2: &mut Mesh,
    lake_shore: &[bool],
    water: [&Mesh; 2],
    estuary_locks: &[[u32; 2]],
) -> TriangleIndex {
    let lod1_target = refined_index_budget(lod1);
    let lod2_target = refined_index_budget(lod2);

    refresh_surface_attributes(lod0);
    let index = TriangleIndex::new(lod0);
    if lake_shore.is_empty() && water.iter().all(|surface| surface.vertices.is_empty()) {
        *lod1 = simplify_estuary_lod(lod0, lod1_target, estuary_locks);
        *lod2 = simplify_estuary_lod(lod1, lod2_target, estuary_locks);
        return index;
    }

    let mut locks = lod0.perimeter_mask();
    lock_water_detail(lod0, &index, water, lake_shore, &mut locks);
    lock_estuary_vertices(lod0, &mut locks, estuary_locks);

    // Each interior vertex in a triangulated surface costs about two triangles.
    // If the water alone leaves less than the far mesh's budget for dry land,
    // bound geometric error at both distances instead of collapsing whole hills.
    let locked_indices = locks
        .iter()
        .filter(|&&locked| locked)
        .count()
        .saturating_mul(6);
    let water_over_budget = locked_indices.saturating_add(lod2_target) >= lod1_target;
    *lod1 = simplify_with_locks(
        lod0,
        lod1_target,
        &mut locks,
        true,
        None,
        water_over_budget.then_some(WATER_LOD1_ERROR_METRES),
    );
    *lod2 = if water_over_budget {
        let mut locks = lod1.perimeter_mask();
        lock_estuary_vertices(lod1, &mut locks, estuary_locks);
        simplify_with_locks(
            lod1,
            lod2_target,
            &mut locks,
            true,
            None,
            Some(WATER_LOD2_ERROR_METRES),
        )
    } else {
        simplify_estuary_lod(lod1, lod2_target, estuary_locks)
    };

    index
}

pub(super) fn regenerate_coastal_lods(
    lod0: &mut Mesh,
    lod1: &mut Mesh,
    lod2: &mut Mesh,
    field: super::coastal_strip::CoastalStripField,
    lake_shore: &[bool],
    water: [&Mesh; 2],
    estuary_locks: &[[u32; 2]],
) -> TriangleIndex {
    // The fully retained collar is additional geometry. Reserve the existing
    // interior budgets too, rather than spending them all on locked faces.
    let collar_indices = coastal_collar_index_count(lod0);
    let lod1_target = refined_index_budget(lod1).saturating_add(collar_indices);
    let lod2_target = refined_index_budget(lod2).saturating_add(collar_indices);
    refresh_surface_attributes(lod0);
    field.apply_boundary_normals(lod0);
    let index = TriangleIndex::new(lod0);
    let lock_coast = |mesh: &Mesh, locks: &mut [bool]| {
        lock_coastal_vertices(mesh, locks);
        lock_estuary_vertices(mesh, locks, estuary_locks);
    };
    let lock_detail = |mesh: &Mesh, locks: &mut [bool]| {
        lock_coast(mesh, locks);
        lock_water_detail(mesh, &index, water, lake_shore, locks);
    };
    *lod1 = simplify_mesh_preserving(lod0, lod1_target, Some(&lock_detail), None);
    *lod2 = simplify_mesh_preserving(lod1, lod2_target, Some(&lock_coast), None);
    index
}

fn lock_water_detail(
    terrain: &Mesh,
    index: &TriangleIndex,
    water: [&Mesh; 2],
    lake_shore: &[bool],
    locks: &mut [bool],
) {
    for surface in water {
        lock_water_support(terrain, index, surface, locks);
    }
    for (lock, &shore) in locks.iter_mut().zip(lake_shore) {
        *lock |= shore;
    }
}

// LOD1 renders the same water as LOD0. Keep the terrain faces under that
// water, including the dry corners of clipped shoreline triangles.
fn lock_water_support(terrain: &Mesh, index: &TriangleIndex, water: &Mesh, locks: &mut [bool]) {
    for point in water.vertices.iter().map(|point| point.truncate()) {
        for &face in index.candidates(point) {
            let offset = face as usize * 3;
            let corners = [
                terrain.triangles[offset],
                terrain.triangles[offset + 1],
                terrain.triangles[offset + 2],
            ]
            .map(|vertex| vertex as usize);
            if corners.iter().all(|&vertex| locks[vertex]) {
                continue;
            }
            if super::sampling::precise_height(
                point,
                corners.map(|vertex| terrain.vertices[vertex]),
            )
            .is_some()
            {
                for vertex in corners {
                    locks[vertex] = true;
                }
            }
        }
    }
}

/// Derive the render hierarchy from the graded collision surface. The staged
/// render meshes from before road grading set the triangle-count targets.
pub(super) fn simplify_graded_lods(
    graded: &Mesh,
    index: &TriangleIndex,
    previous: &[Mesh; 2],
    water: &Mesh,
    preserve: &dyn Fn(Vec3) -> bool,
    pavement: &dyn Fn(Vec2) -> f32,
    road_corridor: &dyn Fn(Vec2, Vec2) -> bool,
) -> [Mesh; 2] {
    let lock_features = |mesh: &Mesh, locks: &mut [bool]| {
        for (locked, &point) in locks.iter_mut().zip(&mesh.vertices) {
            *locked |= preserve(point);
        }
        for face in mesh.triangles.chunks_exact(3) {
            let corners = [face[0], face[1], face[2]].map(|index| index as usize);
            let [a, b, c] = corners.map(|index| mesh.vertices[index].truncate());
            if road_corridor(a.min(b).min(c), a.max(b).max(c)) {
                // Keep all three corners so the exported vertex paint and
                // geometry retain the same cross section across the road and its banks.
                for index in corners {
                    locks[index] = true;
                }
            }
        }
    };
    let simplify = |source: &Mesh, target: &Mesh, locks: &LockFeatures| {
        let coverage: Vec<_> = source
            .vertices
            .iter()
            .map(|vertex| pavement(vertex.truncate()))
            .collect();
        simplify_mesh_preserving(source, target.triangles.len(), Some(locks), Some(&coverage))
    };
    let lod1 = simplify(graded, &previous[0], &|mesh, locks| {
        lock_features(mesh, locks);
        lock_water_support(mesh, index, water, locks);
    });
    let lod2 = simplify(&lod1, &previous[1], &lock_features);
    [lod1, lod2]
}

fn lock_coastal_vertices(mesh: &Mesh, locks: &mut [bool]) {
    for (locked, &point) in locks.iter_mut().zip(&mesh.vertices) {
        *locked |= super::coastal_strip::CoastalStripField::is_blend_vertex(point);
    }
}

/// The sorted XY keys identify the final estuary faces even after compaction
/// or a road grade changes the vertex indices or elevations.
pub(super) fn is_estuary_vertex(point: Vec3, estuary_locks: &[[u32; 2]]) -> bool {
    let key = point.truncate().to_array().map(f32::to_bits);
    estuary_locks.binary_search(&key).is_ok()
}

fn lock_estuary_vertices(mesh: &Mesh, locks: &mut [bool], estuary_locks: &[[u32; 2]]) {
    if estuary_locks.is_empty() {
        return;
    }
    for (locked, &point) in locks.iter_mut().zip(&mesh.vertices) {
        *locked |= is_estuary_vertex(point, estuary_locks);
    }
}

fn coastal_collar_index_count(mesh: &Mesh) -> usize {
    mesh.triangles
        .chunks_exact(3)
        .filter(|triangle| {
            triangle.iter().any(|&index| {
                super::coastal_strip::CoastalStripField::is_blend_vertex(
                    mesh.vertices[index as usize],
                )
            })
        })
        .count()
        .saturating_mul(3)
}

/// The whole-island horizon mesh is derived on demand from finished LOD2.
/// It is deliberately not cached in snapshots or divided into streaming tiles.
pub(super) fn simplify_horizon_mesh(lod2: &Mesh, estuary_locks: &[[u32; 2]]) -> Mesh {
    let target = (lod2.triangles.len() / 4 / 3 * 3).max(3);
    simplify_estuary_lod(lod2, target, estuary_locks)
}

fn simplify_estuary_lod(source: &Mesh, target: usize, estuary_locks: &[[u32; 2]]) -> Mesh {
    if estuary_locks.is_empty() {
        return simplify_mesh(source, target);
    }
    simplify_mesh_preserving(
        source,
        target,
        Some(&|mesh, locks| lock_estuary_vertices(mesh, locks, estuary_locks)),
        None,
    )
}

fn refined_index_budget(mesh: &Mesh) -> usize {
    mesh.triangles.len().saturating_mul(4)
}

fn simplify_mesh(source: &Mesh, target_index_count: usize) -> Mesh {
    simplify_mesh_preserving(source, target_index_count, None, None)
}

fn simplify_mesh_preserving(
    source: &Mesh,
    target_index_count: usize,
    lock_features: Option<&LockFeatures<'_>>,
    pavement: Option<&[f32]>,
) -> Mesh {
    let mut vertex_locks = source.perimeter_mask();
    if let Some(lock_features) = lock_features {
        lock_features(source, &mut vertex_locks);
    }
    simplify_with_locks(
        source,
        target_index_count,
        &mut vertex_locks,
        lock_features.is_some(),
        pavement,
        pavement.map(|_| MAXIMUM_GRADED_LOD_ERROR_METRES),
    )
}

fn simplify_with_locks(
    source: &Mesh,
    target_index_count: usize,
    vertex_locks: &mut [bool],
    preserve_features: bool,
    pavement: Option<&[f32]>,
    maximum_error_metres: Option<f32>,
) -> Mesh {
    let simplify = |planar, locks: &[bool]| {
        let mut mesh = simplify_mesh_inner(
            source,
            target_index_count,
            planar,
            locks,
            pavement,
            maximum_error_metres,
        );
        repair_coastal_simplification(&mut mesh, preserve_features);
        mesh
    };
    let simplified = simplify(false, vertex_locks);
    if projected_triangles_valid(&simplified) {
        return simplified;
    }
    // A valid 3D collapse can invert a height-field triangle in XY. Retry in
    // the support plane with height as a weighted attribute rather than move
    // generated vertices or repair rivers after they have been built.
    let mut planar = simplify(true, vertex_locks);
    if projected_triangles_valid(&planar) {
        return planar;
    }
    if pavement.is_some() && projected_triangles_valid(source) {
        // The flattened simplifier can still collapse a nearly collinear
        // face. Retain the valid source faces around those rejected vertices
        // before retrying with the same geometric error limit.
        for _ in 0..2 {
            if !lock_rejected_grade_faces(source, &planar, vertex_locks) {
                break;
            }
            planar = simplify(true, vertex_locks);
            if projected_triangles_valid(&planar) {
                return planar;
            }
        }
    }
    source.clone()
}

fn lock_rejected_grade_faces(source: &Mesh, candidate: &Mesh, locks: &mut [bool]) -> bool {
    let position_key = |point: Vec3| point.truncate().to_array().map(f32::to_bits);
    let rejected: HashSet<_> = candidate
        .triangles
        .chunks_exact(3)
        .map(|face| [face[0], face[1], face[2]])
        .filter(|&face| {
            crate::mesh::projected_area_twice(&candidate.vertices, face) <= f64::EPSILON
        })
        .flat_map(|face| face.map(|index| position_key(candidate.vertices[index as usize])))
        .collect();
    let mut changed = false;
    for face in source.triangles.chunks_exact(3) {
        if face
            .iter()
            .any(|&index| rejected.contains(&position_key(source.vertices[index as usize])))
        {
            for &index in face {
                changed |= !std::mem::replace(&mut locks[index as usize], true);
            }
        }
    }
    changed
}

fn repair_coastal_simplification(mesh: &mut Mesh, preserve: bool) {
    if preserve && !projected_triangles_valid(mesh) {
        // Repair a reduced mesh by flipping its shared diagonals. Positions,
        // including every locked collar sample, remain unchanged. Avoid
        // retaining the entire fine mesh for a few projected foldovers.
        let normals = std::mem::take(&mut mesh.normals);
        mesh.repair_projected_foldovers_preserving(|_, _| false);
        mesh.normals = normals;
        orient_coastal_slivers(mesh);
    }
}

/// River finishing can leave sub-centimetre folds which remain after diagonal
/// repairs. Correct only their winding; keep the exact sampled positions and
/// normals. Larger folds still require the planar retry or fine-mesh fallback.
fn orient_coastal_slivers(mesh: &mut Mesh) {
    let maximum_area = 1.0e-4 / f64::from(super::ISLAND_WORLD_METRES).powi(2);
    for triangle in mesh.triangles.chunks_exact_mut(3) {
        let area = crate::mesh::projected_area_twice(
            &mesh.vertices,
            [triangle[0], triangle[1], triangle[2]],
        );
        if area < 0.0 && area >= -maximum_area {
            triangle.swap(1, 2);
        }
    }
}

fn projected_triangles_valid(mesh: &Mesh) -> bool {
    mesh.triangles.chunks_exact(3).all(|triangle| {
        crate::mesh::projected_area_twice(&mesh.vertices, [triangle[0], triangle[1], triangle[2]])
            > f64::EPSILON
    })
}

fn simplify_mesh_inner(
    source: &Mesh,
    target_index_count: usize,
    planar: bool,
    vertex_locks: &[bool],
    pavement: Option<&[f32]>,
    maximum_error_metres: Option<f32>,
) -> Mesh {
    let target_index_count = target_index_count
        .min(source.triangles.len())
        .saturating_sub(target_index_count.min(source.triangles.len()) % 3);
    if target_index_count < 3 || target_index_count == source.triangles.len() {
        return source.clone();
    }

    let positions = source
        .vertices
        .iter()
        .map(|position| {
            if planar {
                [position.x, position.y, 0.0]
            } else {
                position.to_array()
            }
        })
        .collect::<Vec<_>>();
    let weights = [
        NORMAL_ATTRIBUTE_WEIGHT,
        NORMAL_ATTRIBUTE_WEIGHT,
        NORMAL_ATTRIBUTE_WEIGHT,
        if planar { 1.0 } else { 0.0 },
        PAVEMENT_ATTRIBUTE_WEIGHT,
    ];
    let attribute_count = weights.len() - usize::from(pavement.is_none());
    let mut attributes = Vec::with_capacity(source.vertices.len() * attribute_count);
    for (index, (normal, position)) in source.normals.iter().zip(&source.vertices).enumerate() {
        attributes.extend([normal.x, normal.y, normal.z, position.z]);
        if let Some(pavement) = pavement {
            attributes.push(pavement[index]);
        }
    }
    let (maximum_error, options) = if let Some(metres) = maximum_error_metres {
        (
            metres / super::ISLAND_WORLD_METRES,
            SimplifyOptions::Regularize | SimplifyOptions::ErrorAbsolute,
        )
    } else {
        (MAXIMUM_SIMPLIFICATION_ERROR, SimplifyOptions::Regularize)
    };
    let triangles = simplify_with_attributes_and_locks_decoder(
        &source.triangles,
        &positions,
        &attributes,
        &weights[..attribute_count],
        attribute_count * size_of::<f32>(),
        vertex_locks,
        target_index_count,
        maximum_error,
        options,
        None,
    );

    compact_mesh(source, triangles)
}

#[cfg(test)]
fn domain_corner_locks(mesh: &Mesh) -> Vec<bool> {
    let bounds = mesh.vertices.iter().fold(
        (f32::MAX, f32::MIN, f32::MAX, f32::MIN),
        |(minimum_x, maximum_x, minimum_y, maximum_y), vertex| {
            (
                minimum_x.min(vertex.x),
                maximum_x.max(vertex.x),
                minimum_y.min(vertex.y),
                maximum_y.max(vertex.y),
            )
        },
    );
    mesh.vertices
        .iter()
        .map(|vertex| {
            let x = vertex.x.to_bits();
            let y = vertex.y.to_bits();
            (x == bounds.0.to_bits() || x == bounds.1.to_bits())
                && (y == bounds.2.to_bits() || y == bounds.3.to_bits())
        })
        .collect()
}

fn compact_mesh(source: &Mesh, triangles: Vec<u32>) -> Mesh {
    let mut source_to_compact = vec![u32::MAX; source.vertices.len()];
    let mut vertices = Vec::new();
    let mut normals = Vec::new();
    let mut uv = Vec::new();
    let triangles = triangles
        .into_iter()
        .map(|source_index| {
            let source_index = source_index as usize;
            let mapped = &mut source_to_compact[source_index];
            if *mapped == u32::MAX {
                *mapped = vertices.len() as u32;
                let vertex = source.vertices[source_index];
                vertices.push(vertex);
                normals.push(source.normals.get(source_index).copied().unwrap_or(Vec3::Z));
                uv.push(
                    source
                        .uv
                        .get(source_index)
                        .copied()
                        .unwrap_or_else(|| vertex.truncate()),
                );
            }
            *mapped
        })
        .collect();
    Mesh {
        vertices,
        normals,
        triangles,
        uv,
    }
}

fn refresh_surface_attributes(mesh: &mut Mesh) {
    mesh.uv = mesh
        .vertices
        .iter()
        .map(|vertex| Vec2::new(vertex.x, vertex.y))
        .collect();
    mesh.calculate_normals();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Vec2, Vec3, terrain::sample_mesh_surface};

    #[test]
    fn validation_accepts_positive_nearly_collinear_faces() {
        let mesh = Mesh {
            vertices: vec![
                Vec3::new(0.16026135, 0.20683776, 0.0),
                Vec3::new(0.68624616, 0.43698743, 0.0),
                Vec3::new(0.4153148, 0.31843883, 0.0),
            ],
            triangles: vec![0, 1, 2],
            ..Mesh::default()
        };
        assert_eq!(mesh.projected_foldover_count(), 0);
        assert!(
            projected_triangles_valid(&mesh),
            "f32 cancellation must not force a full-detail fallback"
        );
    }

    #[test]
    fn coastal_diagonal_repairs_retain_fine_surface_normals() {
        let normal = (Vec3::X + Vec3::Z).normalize();
        let mut mesh = Mesh {
            vertices: vec![
                Vec3::new(0.0, -1.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(1.0, 1.0, 0.0),
                Vec3::new(2.0, 0.0, 0.0),
            ],
            triangles: vec![0, 1, 2, 0, 2, 3],
            normals: vec![normal; 4],
            ..Mesh::default()
        };
        repair_coastal_simplification(&mut mesh, true);
        assert!(projected_triangles_valid(&mesh));
        assert!(mesh.normals.iter().all(|&value| value == normal));
    }

    #[test]
    fn coastal_slivers_keep_their_positions_and_normals_when_reoriented() {
        let mut mesh = Mesh {
            vertices: vec![
                Vec3::new(0.7317489, 0.5421017, 0.017574841),
                Vec3::new(0.7317458, 0.54210496, 0.017569836),
                Vec3::new(0.7317487, 0.5421022, 0.01757404),
            ],
            triangles: vec![0, 1, 2],
            normals: vec![Vec3::Z; 3],
            ..Mesh::default()
        };
        let positions = mesh.vertices.clone();
        assert!(!projected_triangles_valid(&mesh));
        repair_coastal_simplification(&mut mesh, true);
        assert!(projected_triangles_valid(&mesh));
        assert_eq!(mesh.vertices, positions);
        assert_eq!(mesh.normals, vec![Vec3::Z; 3]);
    }

    #[test]
    fn coastal_sliver_repair_rejects_larger_foldovers() {
        let mut mesh = Mesh {
            vertices: vec![Vec3::ZERO, Vec3::Y, Vec3::X],
            triangles: vec![0, 1, 2],
            ..Mesh::default()
        };
        orient_coastal_slivers(&mut mesh);
        assert!(!projected_triangles_valid(&mesh));
        assert_eq!(mesh.triangles, vec![0, 1, 2]);
    }

    #[test]
    fn coarser_lods_are_deterministic_subsets_of_the_finished_surface() {
        let mut lod2 = Mesh::delaunay(&super::super::generation::create_seed_points(42, 32));
        let mut lod1 = lod2.tessellated();
        let mut lod0 = lod1.tessellated().tessellated();
        lod0.vertices.iter_mut().for_each(|vertex| {
            vertex.z = vertex.x.mul_add(vertex.x * 0.2, vertex.y * vertex.y * 0.1);
        });
        lod0.calculate_normals();
        let source = lod0.clone();
        let source_corners = domain_corner_locks(&source);
        let expected_lod1_maximum = lod1.triangles.len() * 4;
        let expected_lod2_maximum = lod2.triangles.len() * 4;

        let index = regenerate_lods(
            &mut lod0,
            &mut lod1,
            &mut lod2,
            &[],
            [&Mesh::default(); 2],
            &[],
        );
        let mut repeated_lod1 = Mesh::default();
        let mut repeated_lod2 = Mesh::default();
        let mut repeated_lod0 = source.clone();
        // Supply the same established budgets as the staged inputs.
        repeated_lod1.triangles.resize(expected_lod1_maximum / 4, 0);
        repeated_lod2.triangles.resize(expected_lod2_maximum / 4, 0);
        regenerate_lods(
            &mut repeated_lod0,
            &mut repeated_lod1,
            &mut repeated_lod2,
            &[],
            [&Mesh::default(); 2],
            &[],
        );

        assert!(lod1.triangles.len() <= expected_lod1_maximum);
        assert!(lod2.triangles.len() <= expected_lod2_maximum);
        assert!(lod2.triangles.len() < lod1.triangles.len());
        assert_eq!(lod1, repeated_lod1);
        assert_eq!(lod2, repeated_lod2);
        for mesh in [&lod1, &lod2] {
            assert!(
                mesh.triangles
                    .iter()
                    .all(|&vertex| { (vertex as usize) < mesh.vertices.len() })
            );
            assert!(mesh.vertices.iter().all(|vertex| {
                source.vertices.contains(vertex)
                    && (sample_mesh_surface(&lod0, &index, vertex.x, vertex.y).0 - vertex.z).abs()
                        < 1.0e-6
            }));
        }
        for (corner, &locked) in source_corners.iter().enumerate() {
            if locked {
                assert!(lod1.vertices.contains(&source.vertices[corner]));
                assert!(lod2.vertices.contains(&source.vertices[corner]));
            }
        }
    }

    #[test]
    fn locked_perimeter_outweighs_an_impossible_tiny_triangle_budget() {
        let mut source = Mesh::delaunay(&[Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y]);
        for _ in 0..3 {
            source = source.tessellated();
        }
        let boundary: Vec<_> = source
            .perimeter_vertices()
            .into_iter()
            .map(|i| source.vertices[i])
            .collect();
        let simplified = simplify_mesh(&source, 6);
        assert!(
            simplified.triangles.len() > 6,
            "two triangles cannot retain this perimeter"
        );
        assert!(boundary.iter().all(|p| simplified.vertices.contains(p)));
        assert!(projected_triangles_valid(&simplified));
    }

    #[test]
    fn water_locks_the_dry_corners_of_its_supporting_face() {
        let terrain = Mesh {
            vertices: vec![Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::ONE],
            triangles: vec![0, 1, 2, 1, 3, 2],
            ..Mesh::default()
        };
        let water = Mesh {
            vertices: vec![
                Vec3::new(0.20, 0.25, 0.5),
                Vec3::new(0.30, 0.25, 0.5),
                Vec3::new(0.25, 0.35, 0.5),
            ],
            triangles: vec![0, 1, 2],
            ..Mesh::default()
        };
        let mut locks = [false; 4];
        lock_water_support(&terrain, &TriangleIndex::new(&terrain), &water, &mut locks);
        assert_eq!(locks, [true, true, true, false]);
    }

    #[test]
    fn narrow_estuary_stays_submerged_with_coarse_render_budgets() {
        let mut terrain = Mesh::delaunay(&[Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y]);
        for _ in 0..5 {
            terrain = terrain.tessellated();
        }
        for point in &mut terrain.vertices {
            point.z = if (point.x - 0.5).abs() <= f32::EPSILON && point.y <= 0.75 {
                -0.001
            } else {
                0.001
            };
        }
        let mut locks: Vec<_> = terrain
            .vertices
            .iter()
            .filter(|point| (point.x - 0.5).abs() <= 0.05 && point.y <= 0.8)
            .map(|point| point.truncate().to_array().map(f32::to_bits))
            .collect();
        locks.sort_unstable();

        let mut lod1 = Mesh {
            triangles: vec![0; 24],
            ..Mesh::default()
        };
        let mut lod2 = Mesh {
            triangles: vec![0; 12],
            ..Mesh::default()
        };
        regenerate_lods(
            &mut terrain,
            &mut lod1,
            &mut lod2,
            &[],
            [&Mesh::default(); 2],
            &locks,
        );
        let horizon = simplify_horizon_mesh(&lod2, &locks);
        for mesh in [&lod1, &lod2, &horizon] {
            assert!(mesh.triangles.len() < terrain.triangles.len());
            let index = TriangleIndex::new(mesh);
            for step in 0..=64_u8 {
                let (height, _) =
                    sample_mesh_surface(mesh, &index, 0.5, 0.75 * f32::from(step) / 64.0);
                assert!(height < 0.0, "estuary closed at step {step}");
            }
        }
    }

    #[test]
    fn dense_shoreline_locks_leave_room_for_the_surrounding_terrain() {
        let mut terrain = Mesh::delaunay(&[Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y]);
        for _ in 0..6 {
            terrain = terrain.tessellated();
        }
        // A 250 m patch with a 20 m hill beside the locked shoreline.
        let peak = Vec2::new(0.03125, 0.0625);
        for point in &mut terrain.vertices {
            *point *= 0.125;
            let distance = point.truncate().distance(peak);
            point.z = (0.01 - 0.4 * distance).max(0.0);
        }
        let shore: Vec<_> = terrain.vertices.iter().map(|p| p.x == 0.0625).collect();
        let mut lod1 = Mesh {
            triangles: vec![0; 24],
            ..Mesh::default()
        };
        let mut lod2 = Mesh {
            triangles: vec![0; 12],
            ..Mesh::default()
        };
        regenerate_lods(
            &mut terrain,
            &mut lod1,
            &mut lod2,
            &shore,
            [&Mesh::default(); 2],
            &[],
        );
        for mesh in [&lod1, &lod2] {
            let index = TriangleIndex::new(mesh);
            for step in -6..=6 {
                let x = peak.x + step as f32 / 512.0;
                let (height, _) = sample_mesh_surface(mesh, &index, x, peak.y);
                let expected = 0.01 - 0.4 * (x - peak.x).abs();
                let error = (height - expected).abs() * crate::ISLAND_WORLD_METRES;
                assert!(error < 1.0, "hill displaced by {error} m at {x}");
            }
        }
    }

    #[test]
    fn a_locked_road_does_not_stretch_the_surrounding_terrain() {
        let mut source = Mesh::delaunay(&[Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y]);
        for _ in 0..6 {
            source = source.tessellated();
        }
        source.calculate_normals();
        let previous = std::array::from_fn(|_| Mesh {
            triangles: vec![0; 24],
            ..Mesh::default()
        });
        let lods = simplify_graded_lods(
            &source,
            &TriangleIndex::new(&source),
            &previous,
            &Mesh::default(),
            &|_| false,
            &|point| {
                if (point.x - 0.5).abs() <= 0.01 {
                    1.0
                } else {
                    0.0
                }
            },
            &|min, max| min.x <= 0.51 && max.x >= 0.49,
        );

        for mesh in lods {
            let longest_edge = mesh
                .triangles
                .chunks_exact(3)
                .map(|face| {
                    let [a, b, c] = [face[0], face[1], face[2]]
                        .map(|index| mesh.vertices[index as usize].truncate());
                    a.distance(b).max(b.distance(c)).max(c.distance(a))
                })
                .fold(0.0, f32::max)
                * crate::ISLAND_WORLD_METRES;
            assert!(longest_edge < 100.0, "terrain edge spans {longest_edge} m");
        }
    }

    #[test]
    fn horizon_lod_reduces_lod2_without_moving_vertices_or_domain_corners() {
        let mut lod2 = Mesh::delaunay(&[Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y]);
        for _ in 0..4 {
            lod2 = lod2.tessellated();
        }
        for vertex in &mut lod2.vertices {
            vertex.z = (vertex.x * 3.0).sin() * (vertex.y * 3.0).sin() * 0.2;
        }
        lod2.calculate_normals();
        let horizon = simplify_horizon_mesh(&lod2, &[]);
        assert_eq!(horizon, simplify_horizon_mesh(&lod2, &[]));
        assert!(!horizon.triangles.is_empty());
        assert!(horizon.triangles.len() <= lod2.triangles.len() / 4);
        assert!(
            horizon
                .vertices
                .iter()
                .all(|vertex| lod2.vertices.contains(vertex))
        );
        assert!(
            horizon
                .triangles
                .iter()
                .all(|&index| (index as usize) < horizon.vertices.len())
        );
        for (vertex, locked) in lod2.vertices.iter().zip(domain_corner_locks(&lod2)) {
            if locked {
                assert!(horizon.vertices.contains(vertex));
            }
        }
        assert!(horizon.vertices.iter().map(|v| v.z).fold(0.0_f32, f32::max) > 0.15);
    }

    #[test]
    fn compact_mesh_preserves_selected_vertex_attributes() {
        let mut source = Mesh {
            vertices: vec![Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::ONE],
            normals: Vec::new(),
            triangles: vec![0, 1, 2, 1, 3, 2],
            uv: vec![Vec2::ZERO, Vec2::X, Vec2::Y, Vec2::ONE],
        };
        source.calculate_normals();

        let compact = compact_mesh(&source, vec![1, 3, 2]);

        assert_eq!(compact.vertices, vec![Vec3::X, Vec3::ONE, Vec3::Y]);
        assert_eq!(
            compact.normals,
            vec![source.normals[1], source.normals[3], source.normals[2]]
        );
        assert_eq!(compact.uv, vec![Vec2::X, Vec2::ONE, Vec2::Y]);
        assert_eq!(compact.triangles, vec![0, 1, 2]);
    }
}
