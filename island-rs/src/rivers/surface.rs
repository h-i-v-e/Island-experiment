//! Bind water to the terrain's inclination along flow, then clip bank contacts.
use std::collections::{BTreeMap, HashMap, btree_map::Entry};

use super::{Mesh, RIVER_SURFACE_OFFSET, Vec2, Vec3, WATERFALL_WATER_CLEARANCE, is_river_boundary};
use crate::mesh::EdgeSplitStencil;

pub(super) fn blend_flow_axes(from: Vec2, to: Vec2, weight: f32, fallback: Vec2) -> Vec2 {
    // Both signs define the same vertical plane. Align them before blending
    // so near-opposite tangents do not rotate the plane across a tight bend.
    let aligned = if from.dot(to) < 0.0 { -to } else { to };
    from.lerp(aligned, weight)
        .try_normalize()
        .unwrap_or(fallback)
}

fn flow_alignment(normal: Vec3, direction: Vec2) -> f32 {
    if direction == Vec2::ZERO {
        return normal.z.clamp(0.0, 1.0);
    }
    // A steep sidewall is flat in the vertical plane through the flow.
    let projected = Vec2::new(normal.truncate().dot(direction), normal.z);
    if projected.length_squared() <= f32::EPSILON.powi(2) {
        1.0
    } else {
        (normal.z / projected.length()).clamp(0.0, 1.0)
    }
}

pub(super) fn water_height(
    bed: f32,
    hydraulic: f32,
    normal: Vec3,
    direction: Vec2,
    boundary: bool,
) -> f32 {
    if hydraulic <= 0.0 {
        return hydraulic.min(bed + WATERFALL_WATER_CLEARANCE);
    }
    let alignment = flow_alignment(normal, direction);
    let flat = alignment * alignment * (3.0 - 2.0 * alignment);
    let regular = if boundary {
        hydraulic.min(bed)
    } else {
        hydraulic + RIVER_SURFACE_OFFSET
    };
    let hugging = bed + WATERFALL_WATER_CLEARANCE;
    let water = (regular - hugging).mul_add(flat, hugging);
    if boundary { water.min(bed) } else { water }
}

#[derive(Clone, Copy)]
struct Corner {
    id: u32,
    fields: [f32; 3],
}

pub(super) fn water_heights(
    terrain: &Mesh,
    coverage: &[u8],
    surfaces: &[f32],
    flow_directions: &[Vec2],
) -> impl Iterator<Item = f32> {
    terrain
        .vertices
        .iter()
        .enumerate()
        .map(move |(i, position)| {
            water_height(
                position.z,
                surfaces[i],
                terrain.normals.get(i).copied().unwrap_or(Vec3::Z),
                flow_directions.get(i).copied().unwrap_or(Vec2::ZERO),
                is_river_boundary(coverage[i]),
            )
        })
}

#[cfg(test)]
pub(super) fn build(terrain: &Mesh, coverage: &[u8], surfaces: &[f32], uv: &[Vec2]) -> Mesh {
    let heights: Vec<_> = water_heights(terrain, coverage, surfaces, &[]).collect();
    build_with_heights(terrain, coverage, &heights, uv)
}

/// Keep the inclination blend frozen through final contact grading.
#[cfg(test)]
pub(super) fn build_with_heights(
    terrain: &Mesh,
    coverage: &[u8],
    heights: &[f32],
    uv: &[Vec2],
) -> Mesh {
    build_water_faces(
        terrain,
        coverage,
        heights,
        uv,
        WaterFaceMasks::default(),
        &mut WaterBed::default(),
    )
}

#[derive(Clone, Copy, Default)]
pub(super) struct WaterFaceMasks<'a> {
    pub(super) excluded: &'a [bool],
    pub(super) joins: &'a [bool],
    pub(super) ocean: &'a [bool],
}

/// Record contacts on the finished terrain. Reusing the clipping fractions
/// keeps both sides of the shoreline coincident without moving a graded bank.
/// The default is a no-op for preview and area calculations.
#[derive(Default)]
pub(crate) struct WaterBed {
    pub(super) wet: Vec<bool>,
    contacts: BTreeMap<(u32, u32), (f32, f32)>,
}

impl WaterBed {
    pub(crate) fn new(vertex_count: usize) -> Self {
        Self {
            wet: vec![false; vertex_count],
            ..Self::default()
        }
    }

    pub(super) fn contact(&mut self, terrain: &Mesh, edge: [u32; 2], t: f32, height: f32) -> Vec3 {
        let [a, b] = edge;
        debug_assert!(a < b);
        let [start, end] = edge.map(|i| terrain.vertices[i as usize]);
        if self.wet.is_empty() || height <= 0.0 {
            return start.lerp(end, t).with_z(height);
        }
        // A river and lake can clip the same edge. Reuse the first cut even
        // if the two equivalent interpolation formulas round differently.
        let entry = match self.contacts.entry((a, b)) {
            Entry::Occupied(entry) => {
                let &(fraction, level) = entry.get();
                return start.lerp(end, fraction).with_z(level);
            }
            Entry::Vacant(entry) => entry,
        };
        let point = start.lerp(end, t).with_z(height);
        // Very short cuts can round back to an existing vertex in projection.
        for i in edge {
            if point.truncate() == terrain.vertices[i as usize].truncate() {
                self.wet[i as usize] = true;
                return point;
            }
        }
        entry.insert((t, height));
        point
    }

    pub(crate) fn split_banks(mut self, terrain: &mut Mesh) -> (Vec<bool>, Vec<EdgeSplitStencil>) {
        if self.contacts.is_empty() {
            return (self.wet, Vec::new());
        }
        let fractions = self
            .contacts
            .iter()
            .map(|(&edge, &(t, _))| (edge, t))
            .collect();
        let splits = terrain.split_edges(&fractions);
        for split in &splits {
            let [a, b] = split.edge;
            terrain.vertices[split.vertex as usize].z = self.contacts[&(a, b)].1;
        }
        self.wet.resize(terrain.vertices.len(), true);
        (self.wet, splits)
    }
}

pub(super) fn build_water_faces(
    terrain: &Mesh,
    coverage: &[u8],
    heights: &[f32],
    uv: &[Vec2],
    masks: WaterFaceMasks<'_>,
    water_bed: &mut WaterBed,
) -> Mesh {
    let mut out = Mesh::default();
    let mut vertices = vec![None; terrain.vertices.len()];
    let mut edges = BTreeMap::new();
    let fields: Vec<_> = heights
        .iter()
        .zip(&terrain.vertices)
        .map(|(&water, bed)| {
            // One global snap for all incident faces prevents endpoint slivers.
            [water - bed.z, water, bed.z].map(|v| if v.abs() < 1.0e-9 { 0.0 } else { v })
        })
        .collect();
    let mut polygon = Vec::with_capacity(6);
    let mut clipped = Vec::with_capacity(6);
    for (face_index, face) in terrain.triangles.chunks_exact(3).enumerate() {
        let coast = face
            .iter()
            .any(|&index| masks.ocean.get(index as usize) == Some(&true));
        if masks.excluded.get(face_index).copied().unwrap_or(false)
            || (!masks.joins.get(face_index).copied().unwrap_or(false)
                && face.iter().any(|&i| coverage[i as usize] == 0))
            || face.iter().all(|&i| fields[i as usize][0] <= 0.0)
            || face.iter().all(|&i| fields[i as usize][1] <= 0.0)
            || (coast && face.iter().all(|&i| fields[i as usize][2] <= 0.0))
        {
            continue;
        }
        polygon.clear();
        for &i in face {
            let i = i as usize;
            let id = *vertices[i].get_or_insert_with(|| {
                let mut point = terrain.vertices[i];
                if fields[i][0] != 0.0 {
                    point.z = heights[i];
                }
                append(&mut out, point, uv[i])
            });
            polygon.push(Corner {
                id,
                fields: fields[i],
            });
        }
        // The last plane is the final seabed, independent of the river height.
        // It only applies where the terrain is actually connected to the sea.
        for plane in 0..if coast { 3 } else { 2 } {
            clipped.clear();
            for i in 0..polygon.len() {
                let a = polygon[i];
                let b = polygon[(i + 1) % polygon.len()];
                let wet_a = a.fields[plane] > 0.0;
                let wet_b = b.fields[plane] > 0.0;
                if wet_a {
                    clipped.push(a);
                }
                if wet_a != wet_b {
                    // The first plane still has the original terrain corners.
                    // Always interpolate along the same ordered edge as split_edges.
                    let edge = (plane == 0).then(|| [face[i], face[(i + 1) % 3]]);
                    let forward = edge.map_or(a.id < b.id, |[from, to]| from < to);
                    let (a, b) = if forward { (a, b) } else { (b, a) };
                    let t = a.fields[plane] / (a.fields[plane] - b.fields[plane]);
                    let corner = if t <= 0.0 {
                        a
                    } else if t >= 1.0 {
                        b
                    } else {
                        let id = *edges.entry((plane, a.id, b.id)).or_insert_with(|| {
                            let start = out.vertices[a.id as usize];
                            let end = out.vertices[b.id as usize];
                            let point = if let Some([from, to]) = edge {
                                // Keep a shared lake level bit-exact even on a sloping bank.
                                let height = (end.z - start.z).mul_add(t, start.z);
                                water_bed.contact(terrain, [from.min(to), from.max(to)], t, height)
                            } else {
                                start.lerp(end, t)
                            };
                            let uv = out.uv[a.id as usize].lerp(out.uv[b.id as usize], t);
                            append(&mut out, point, uv)
                        });
                        Corner {
                            id,
                            fields: std::array::from_fn(|j| {
                                (b.fields[j] - a.fields[j]).mul_add(t, a.fields[j])
                            }),
                        }
                    };
                    clipped.push(corner);
                }
            }
            std::mem::swap(&mut polygon, &mut clipped);
        }
        if append_polygon(&mut out, &polygon) && !water_bed.wet.is_empty() {
            for &i in face {
                water_bed.wet[i as usize] |= fields[i as usize][0] >= 0.0;
            }
        }
    }
    out.calculate_normals();
    clip_above_sea(out)
}

fn append_polygon(out: &mut Mesh, polygon: &[Corner]) -> bool {
    let previous = out.triangles.len();
    for i in 1..polygon.len().saturating_sub(1) {
        let face = [polygon[0].id, polygon[i].id, polygon[i + 1].id];
        let [a, b, c] = face.map(|id| out.vertices[id as usize].as_dvec3());
        if (b - a).cross(c - a).z > 0.0 {
            out.triangles.extend(face);
        }
    }
    out.triangles.len() > previous
}

/// Float clipping can round two distinct edge intersections to the same
/// position. Drop only collapsed/inverted projected faces, with no area cutoff
/// that could remove a valid thin bank contact. Also run after final bank burial.
pub(crate) fn clip_above_sea(mut mesh: Mesh) -> Mesh {
    for point in &mut mesh.vertices {
        if point.z.abs() < 1.0e-9 {
            point.z = 0.0;
        }
    }
    let mut mesh = mesh.clipped_above(0.0);
    // Different source edges can round to the same contact. Retain one shared
    // index, otherwise the artificial seam is mistaken for a dry river bank.
    let mut contacts = HashMap::with_capacity(mesh.vertices.len());
    let mapping: Vec<_> = mesh
        .vertices
        .iter()
        .enumerate()
        .map(|(i, point)| {
            let key = point.to_array().map(f32::to_bits);
            *contacts
                .entry(key)
                .or_insert_with(|| u32::try_from(i).expect("bounded river mesh"))
        })
        .collect();
    let mut welded = false;
    for i in &mut mesh.triangles {
        let shared = mapping[*i as usize];
        welded |= shared != *i;
        *i = shared;
    }
    let mut write = 0;
    for read in (0..mesh.triangles.len()).step_by(3) {
        let [a, b, c] = [
            mesh.triangles[read],
            mesh.triangles[read + 1],
            mesh.triangles[read + 2],
        ]
        .map(|i| mesh.vertices[i as usize].as_dvec3());
        if (b - a).cross(c - a).z > 0.0 && a.z.max(b.z).max(c.z) > 0.0 {
            mesh.triangles.copy_within(read..read + 3, write);
            write += 3;
        }
    }
    if !welded && write == mesh.triangles.len() {
        return mesh;
    }
    mesh.triangles.truncate(write);
    mesh.calculate_normals();
    mesh.clipped_above(0.0)
}

#[allow(clippy::cast_possible_truncation)]
fn append(mesh: &mut Mesh, position: Vec3, uv: Vec2) -> u32 {
    let id = mesh.vertices.len() as u32;
    mesh.vertices.push(position);
    mesh.uv.push(uv);
    id
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipped_river_splits_the_bank_and_leaves_the_dry_corners_unpainted() {
        let mut terrain = Mesh {
            vertices: vec![
                Vec3::new(0., 0., 0.01),
                Vec3::new(1., 0., 0.03),
                Vec3::new(0., 1., 0.03),
                Vec3::new(1., 1., 0.03),
            ],
            triangles: vec![0, 1, 2, 1, 3, 2],
            ..Mesh::default()
        };
        let mut bed = WaterBed::new(4);
        let water = build_water_faces(
            &terrain,
            &[1; 4],
            &[0.02; 4],
            &[Vec2::ZERO; 4],
            WaterFaceMasks::default(),
            &mut bed,
        );
        assert!(!water.triangles.is_empty());
        let (wet, splits) = bed.split_banks(&mut terrain);
        assert_eq!(splits.len(), 2);
        assert_eq!(wet, [true, false, false, false, true, true]);
        for split in splits {
            assert!(
                water
                    .vertices
                    .contains(&terrain.vertices[split.vertex as usize])
            );
        }
        assert!(
            terrain
                .triangles
                .chunks_exact(3)
                .any(|f| f.contains(&4) && f.contains(&5))
        );
    }

    #[test]
    fn estuary_river_surface_stops_at_the_seabed_contour() {
        let terrain = Mesh {
            vertices: vec![
                Vec3::new(-1., 0., -0.02),
                Vec3::new(1., 0., 0.02),
                Vec3::new(-1., 1., -0.02),
                Vec3::new(1., 1., 0.02),
            ],
            triangles: vec![0, 1, 2, 1, 3, 2],
            ..Mesh::default()
        };
        let build = |ocean| {
            build_water_faces(
                &terrain,
                &[1; 4],
                &[0.05; 4],
                &[Vec2::ZERO; 4],
                WaterFaceMasks {
                    ocean,
                    ..WaterFaceMasks::default()
                },
                &mut WaterBed::default(),
            )
        };
        let coast = build(&[true, false, true, false]);
        assert!(!coast.triangles.is_empty());
        assert!(coast.vertices.iter().all(|point| point.x >= 0.0));
        assert!(
            coast
                .vertices
                .iter()
                .any(|point| point.x == 0.0 && point.z > 0.0)
        );
        assert!(build(&[]).vertices.iter().any(|point| point.x < 0.0));
    }

    #[test]
    fn coincident_contacts_are_shared_instead_of_becoming_artificial_dry_banks() {
        let mut vertices = vec![
            Vec3::new(0.0, 0.0, 0.01),
            Vec3::new(1.0, 0.0, 0.01),
            Vec3::new(1.0, 1.0, 0.01),
            Vec3::new(0.0, 1.0, 0.01),
        ];
        vertices.extend([Vec3::new(0.5, 0.5, 0.01); 4]);
        let mesh = clip_above_sea(Mesh {
            vertices,
            triangles: vec![0, 1, 4, 1, 2, 5, 2, 3, 6, 3, 0, 7],
            ..Mesh::default()
        });
        assert_eq!(mesh.vertices.len(), 5);
        assert_eq!(mesh.triangles.len(), 12);
        assert_eq!(mesh.perimeter_vertices().len(), 4);
    }

    #[test]
    fn rounded_sea_intersections_drop_only_collapsed_faces_and_keep_thin_contacts() {
        let source = Mesh {
            vertices: vec![
                Vec3::new(0.7, 0.8, -1.0e-12),
                Vec3::new(0.7001, 0.8001, 0.01),
                Vec3::new(0.7001, 0.8002, 0.01),
            ],
            triangles: vec![0, 1, 2],
            ..Mesh::default()
        };
        let raw = source.clipped_above(0.0);
        assert_eq!(raw.triangles.len(), 6);
        let cleaned = clip_above_sea(raw);
        assert_eq!(cleaned.triangles.len(), 3);
        assert_eq!(cleaned.vertices.len(), 3);
        let thin = Mesh {
            vertices: vec![
                Vec3::new(0.7, 0.8, 0.01),
                Vec3::new(0.7001, 0.8, 0.01),
                Vec3::new(0.7001, 0.8_f32.next_up(), 0.01),
            ],
            triangles: vec![0, 1, 2],
            ..Mesh::default()
        };
        let retained = clip_above_sea(thin);
        assert_eq!(retained.triangles.len(), 3);
    }

    #[test]
    fn inclination_blends_the_whole_surface_and_keeps_dry_banks_in_contact() {
        let bed = 0.04;
        let hydraulic = 0.05;
        let vertical = water_height(bed, hydraulic, Vec3::X, Vec2::X, false);
        let flat = water_height(bed, hydraulic, Vec3::Z, Vec2::X, false);
        let halfway = water_height(
            bed,
            hydraulic,
            Vec3::new(0.75_f32.sqrt(), 0.0, 0.5),
            Vec2::X,
            false,
        );
        assert!((vertical - bed - WATERFALL_WATER_CLEARANCE).abs() < 1.0e-8);
        assert!((flat - hydraulic - RIVER_SURFACE_OFFSET).abs() < 1.0e-8);
        assert!((halfway - (vertical + flat) * 0.5).abs() < 1.0e-8);
        for normal in [Vec3::X, Vec3::Z, Vec3::new(0.75_f32.sqrt(), 0.0, 0.5)] {
            assert!(water_height(bed, hydraulic, normal, Vec2::X, true) <= bed);
            assert!(water_height(-0.001, 0.0, normal, Vec2::X, false) <= 0.0);
        }
    }

    #[test]
    fn steep_side_banks_do_not_pull_water_above_the_hydraulic_surface() {
        const SIZE: f32 = crate::ISLAND_WORLD_METRES;
        let section = [
            (-1.8, 0.9),
            (-1.7, 0.4),
            (-1.6, -0.8),
            (0.0, -0.8),
            (1.6, -0.8),
            (1.7, 0.4),
            (1.8, 0.9),
        ];
        let hydraulic = |x: f32| (10.0 - x * 0.01) / SIZE;
        let mut terrain = Mesh::default();
        let mut levels = Vec::new();
        let mut coverage = Vec::new();
        for x in [0.0, 2.0, 4.0] {
            for (column, (y, offset)) in section.into_iter().enumerate() {
                terrain
                    .vertices
                    .push(Vec3::new(x / SIZE, y / SIZE, hydraulic(x) + offset / SIZE));
                levels.push(hydraulic(x));
                let edge = column == 0 || column + 1 == section.len();
                coverage.push(
                    2 | if edge {
                        super::super::RIVER_BOUNDARY
                    } else {
                        0
                    },
                );
            }
        }
        let width = section.len() as u32;
        for row in 0..2 {
            for column in 0..width - 1 {
                let a = row * width + column;
                let b = a + width;
                terrain.triangles.extend([a, b, a + 1, a + 1, b, b + 1]);
            }
        }
        terrain.calculate_normals();
        let uv = vec![Vec2::ZERO; levels.len()];
        let full_normal = build(&terrain, &coverage, &levels, &uv);
        let directions = vec![Vec2::X; levels.len()];
        let heights: Vec<_> = water_heights(&terrain, &coverage, &levels, &directions).collect();
        let streamwise = build_with_heights(&terrain, &coverage, &heights, &uv);
        let excess = |point: &Vec3| point.z - hydraulic(point.x * SIZE) - RIVER_SURFACE_OFFSET;
        assert!(full_normal.vertices.iter().any(|p| excess(p) * SIZE > 0.1));
        assert!(!streamwise.triangles.is_empty());
        assert!(streamwise.vertices.iter().all(|p| excess(p) < 1.0e-7));
        assert!((flow_alignment(Vec3::Y, Vec2::X) - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn blending_a_tight_flow_reversal_keeps_the_local_axis() {
        let returning = Vec2::new(-1.0, 0.01).normalize();
        let axis = blend_flow_axes(Vec2::X, returning, 0.5, Vec2::X);
        assert!(axis.dot(Vec2::X).abs() > 0.999);
    }

    #[test]
    fn clipped_bank_intersections_touch_the_terrain_and_share_the_sea_handoff() {
        let terrain = Mesh {
            vertices: vec![
                Vec3::new(0.0, 0.0, -0.02),
                Vec3::new(1.0, 0.0, 0.02),
                Vec3::new(1.0, 1.0, 0.04),
                Vec3::new(0.0, 1.0, 0.02),
            ],
            normals: vec![Vec3::Z; 4],
            triangles: vec![0, 1, 2, 0, 2, 3],
            ..Mesh::default()
        };
        let water = build(
            &terrain,
            &[2, 2, 1 | super::super::RIVER_BOUNDARY, 2],
            &[-0.01, 0.03, 0.03, 0.03],
            &[Vec2::ZERO; 4],
        );
        assert!(!water.triangles.is_empty());
        assert!(water.vertices.iter().all(|p| p.z >= -1.0e-9));
        // The dry high corner is clipped back to its sloping terrain plane.
        assert!(!water.vertices.iter().any(|p| p.truncate() == Vec2::ONE));
        let mut contacts = 0;
        for p in &water.vertices {
            let ground = if p.x >= p.y {
                0.04 * p.x + 0.02 * p.y - 0.02
            } else {
                0.02 * p.x + 0.04 * p.y - 0.02
            };
            assert!(p.z >= ground - 1.0e-7);
            if (p.z - ground).abs() < 1.0e-7 && p.z > 0.0 {
                contacts += 1;
            }
        }
        assert!(contacts >= 2);
        assert!(water.vertices.iter().any(|p| p.z.abs() < 1.0e-8));
    }
}
