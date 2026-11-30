//! Clip the shared water field against actual terrain triangle planes. Bank
//! intersections are cached per terrain edge, so adjacent water faces agree.
use crate::{DVec3, PlanetError, PlanetMesh};
use std::collections::BTreeMap;

const LEVEL_TOLERANCE: f64 = 1.0e-10;

#[derive(Debug, Default, PartialEq)]
pub struct RiverSurface {
    pub positions: Vec<DVec3>,
    pub normals: Vec<DVec3>,
    pub triangles: Vec<[u32; 3]>,
    /// The supporting terrain triangle for each water triangle.
    pub terrain_faces: Vec<usize>,
    /// Whether each emitted triangle lies at a standing lake's spill level.
    pub standing_faces: Vec<bool>,
}

#[derive(Clone, Copy)]
struct Corner {
    id: u32,
    fields: [f64; 2],
    support_edges: u8,
}

#[cfg(test)]
pub(super) fn build(mesh: &PlanetMesh, heights: &[f64], water: &[f64]) -> RiverSurface {
    build_with_sources(mesh, heights, water).surface
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Source {
    Terrain(usize),
    Edge { vertices: [u32; 2], fraction: f64 },
    Sea,
}

pub(super) struct BuiltSurface {
    pub surface: RiverSurface,
    pub sources: Vec<Source>,
}

pub(super) fn build_with_sources(
    mesh: &PlanetMesh,
    heights: &[f64],
    water: &[f64],
) -> BuiltSurface {
    clip_water(mesh, heights, water, LakeClip::default())
}

pub(super) fn build_with_lakes(
    mesh: &PlanetMesh,
    heights: &[f64],
    river_water: &[f64],
    lake_levels: &[Option<f64>],
) -> (RiverSurface, Vec<f64>) {
    if lake_levels.iter().all(Option::is_none) {
        return (
            build_with_sources(mesh, heights, river_water).surface,
            river_water.to_vec(),
        );
    }
    let mut water: Vec<_> = river_water
        .iter()
        .zip(lake_levels)
        .map(|(&river, &lake)| lake.unwrap_or(river))
        .collect();
    let mut at_spill = vec![false; water.len()];
    for face in &mesh.triangles {
        let vertices = face.map(|vertex| vertex as usize);
        let levels = vertices.map(|vertex| lake_levels[vertex]);
        if levels.iter().all(Option::is_none) {
            continue;
        }
        for vertex in vertices {
            let height = heights[vertex];
            let elevation = &mut water[vertex];
            if *elevation < height
                && lake_levels[vertex].is_none()
                && matches_spill(&levels, height)
            {
                // Reuse the terrain corner when separate lake edges
                // intersect the same vertex at spill elevation.
                *elevation = height;
            }
            // A flowing outlet at the spill uses the same shoreline solve
            // from both sides of the standing-water boundary.
            at_spill[vertex] |= matches_spill(&levels, *elevation);
        }
    }
    let lakes = LakeClip {
        levels: lake_levels,
        at_spill: &at_spill,
    };
    (clip_water(mesh, heights, &water, lakes).surface, water)
}

fn matches_spill(levels: &[Option<f64>], elevation: f64) -> bool {
    levels
        .iter()
        .flatten()
        .any(|&level| (level - elevation).abs() < LEVEL_TOLERANCE)
}

#[derive(Clone, Copy, Default)]
struct LakeClip<'a> {
    levels: &'a [Option<f64>],
    at_spill: &'a [bool],
}

impl LakeClip<'_> {
    fn intersection(
        self,
        mesh: &PlanetMesh,
        heights: &[f64],
        sources: [Source; 2],
        corners: [Corner; 2],
    ) -> Option<(DVec3, [f64; 2])> {
        let [Source::Terrain(a), Source::Terrain(b)] = sources else {
            return None;
        };
        let (wet, dry, level, dry_clearance) = if corners[0].fields[0] > 0.0 {
            (a, b, corners[0].fields[1], corners[1].fields[0])
        } else {
            (b, a, corners[1].fields[1], corners[0].fields[0])
        };
        if !self.at_spill.get(wet).copied().unwrap_or(false) || heights[dry] < level {
            return None;
        }
        if dry_clearance == 0.0 && heights[dry] - level < LEVEL_TOLERANCE {
            // Use the corner shared by the river and lake at a snapped shore.
            return None;
        }
        let start = mesh.directions[wet] * (1.0 + heights[wet]);
        let end = mesh.directions[dry] * (1.0 + heights[dry]);
        let point = sphere_intersection(start, end, 1.0 + level);
        Some((point, [0.0, level]))
    }

    fn standing_level(self, face: [u32; 3]) -> Option<f64> {
        face.iter()
            .find_map(|&vertex| self.levels.get(vertex as usize).copied().flatten())
    }
}

fn sphere_intersection(start: DVec3, end: DVec3, radius: f64) -> DVec3 {
    let edge = end - start;
    let edge_squared = edge.length_squared();
    let projection = start.dot(edge);
    let clearance = start.length_squared() - radius * radius;
    let root = projection
        .mul_add(projection, -edge_squared * clearance)
        .sqrt();
    // Use the positive root in the form that avoids subtracting nearby values.
    let fraction = if projection >= 0.0 {
        -clearance / (projection + root)
    } else {
        (root - projection) / edge_squared
    };
    start.lerp(end, fraction.clamp(0.0, 1.0))
}

#[allow(clippy::too_many_lines)]
fn clip_water(
    mesh: &PlanetMesh,
    heights: &[f64],
    water: &[f64],
    lakes: LakeClip<'_>,
) -> BuiltSurface {
    let mut result = RiverSurface::default();
    let mut sources = Vec::new();
    let mut vertices = vec![None; heights.len()];
    let mut edges = BTreeMap::new();
    let fields: Vec<_> = water
        .iter()
        .zip(heights)
        .map(|(&w, &h)| clip_fields(h, w))
        .collect();
    let mut polygon = Vec::with_capacity(6);
    let mut clipped = Vec::with_capacity(6);
    for (face_id, &face) in mesh.triangles.iter().enumerate() {
        if face.iter().all(|&i| fields[i as usize][1] <= 0.0)
            || face.iter().all(|&i| fields[i as usize][0] <= 0.0)
        {
            continue;
        }
        let standing_level = lakes.standing_level(face);
        polygon.clear();
        for (index, vertex) in face.into_iter().enumerate() {
            let i = vertex as usize;
            let id = *vertices[i].get_or_insert_with(|| {
                sources.push(Source::Terrain(i));
                append(&mut result, mesh.directions[i] * (1.0 + fields[i][1]))
            });
            polygon.push(Corner {
                id,
                fields: fields[i],
                support_edges: (1 << index) | (1 << ((index + 2) % 3)),
            });
        }
        // The bank is an actual terrain intersection, never a width clip
        // through open water. The second plane is the sea handoff.
        for plane in 0..2 {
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
                    let (a, b) = if a.id < b.id { (a, b) } else { (b, a) };
                    let t = a.fields[plane] / (a.fields[plane] - b.fields[plane]);
                    let start = result.positions[a.id as usize];
                    let end = result.positions[b.id as usize];
                    let shore = if plane == 0 {
                        lakes.intersection(
                            mesh,
                            heights,
                            [sources[a.id as usize], sources[b.id as usize]],
                            [a, b],
                        )
                    } else {
                        None
                    };
                    let point = shore.map_or_else(|| start.lerp(end, t), |(point, _)| point);
                    // Two-plane clipping can produce the same corner twice,
                    // differing only by a radial unit's last few bits. Reuse
                    // its ID globally instead of emitting an inverted sliver;
                    // real thin triangles keep all their distinct vertices.
                    let rounding = (4.0 * f64::EPSILON).powi(2)
                        * start.length_squared().max(end.length_squared());
                    let intersection = if (shore.is_none() && t <= 0.0)
                        || point.distance_squared(start) <= rounding
                    {
                        a
                    } else if (shore.is_none() && t >= 1.0)
                        || point.distance_squared(end) <= rounding
                    {
                        b
                    } else {
                        let id = *edges.entry((plane, a.id, b.id)).or_insert_with(|| {
                            let source = if plane == 0 {
                                bank_source(
                                    mesh,
                                    heights,
                                    sources[a.id as usize],
                                    sources[b.id as usize],
                                    point,
                                )
                            } else {
                                Source::Sea
                            };
                            sources.push(source);
                            append(&mut result, point)
                        });
                        Corner {
                            id,
                            support_edges: a.support_edges & b.support_edges,
                            fields: shore.map_or_else(
                                || {
                                    std::array::from_fn(|j| {
                                        a.fields[j] + (b.fields[j] - a.fields[j]) * t
                                    })
                                },
                                |(_, fields)| fields,
                            ),
                        }
                    };
                    clipped.push(intersection);
                }
            }
            std::mem::swap(&mut polygon, &mut clipped);
        }
        polygon.dedup_by_key(|corner| corner.id);
        if polygon.len() > 1 && polygon[0].id == polygon[polygon.len() - 1].id {
            polygon.pop();
        }
        let first = result.triangles.len();
        triangulate(&polygon, &result.positions, &mut result.triangles);
        for face in &result.triangles[first..] {
            let [a, b, c] = face.map(|id| result.positions[id as usize]);
            result.terrain_faces.push(face_id);
            result
                .standing_faces
                .push(standing_level.is_some_and(|level| {
                    [a, b, c]
                        .iter()
                        .all(|point| (point.length() - 1.0 - level).abs() < LEVEL_TOLERANCE)
                }));
        }
    }
    calculate_normals(&mut result);
    BuiltSurface {
        surface: result,
        sources,
    }
}

fn triangulate(polygon: &[Corner], positions: &[DVec3], triangles: &mut Vec<[u32; 3]>) -> bool {
    if polygon.len() < 3 {
        return true;
    }
    let start = triangles.len();
    let first = polygon[0];
    let last = polygon[polygon.len() - 1];
    // Try the usual fan first. A spherical shore can put two separate
    // contacts on a terrain edge, where a fan triangle may be radial and
    // have zero projected area. Switch diagonals without losing the contacts.
    for split in (1..polygon.len() - 1).rev() {
        let middle = polygon[split];
        if first.support_edges & middle.support_edges & last.support_edges != 0 {
            continue;
        }
        let face = [first.id, middle.id, last.id];
        let [a, b, c] = face.map(|id| positions[id as usize]);
        if (b - a).cross(c - a).dot(a + b + c) <= 0.0 {
            continue;
        }
        if triangulate(&polygon[..=split], positions, triangles)
            && triangulate(&polygon[split..], positions, triangles)
        {
            triangles.push(face);
            return true;
        }
        triangles.truncate(start);
    }
    false
}

fn clip_fields(h: f64, w: f64) -> [f64; 2] {
    // Snap both clip fields globally. Tiny positive sea heights from
    // minimum drainage grades otherwise create duplicate near-endpoint
    // intersections and inverted slivers at the sea handoff.
    let w = if w.abs() < LEVEL_TOLERANCE { 0.0 } else { w };
    let clearance = (1.0 + w) / (1.0 + h) - 1.0;
    // Snap near-equal input corners once for ALL incident faces. Per-edge
    // snapping can merge one side of a tiny cut while leaving the other.
    // This is below the existing bed/bank tolerances and GPU precision.
    [
        if clearance.abs() < LEVEL_TOLERANCE {
            0.0
        } else {
            clearance
        },
        w,
    ]
}

fn calculate_normals(surface: &mut RiverSurface) {
    surface.normals.resize(surface.positions.len(), DVec3::ZERO);
    for (face, &standing) in surface.triangles.iter().zip(&surface.standing_faces) {
        let [a, b, c] = face.map(|i| surface.positions[i as usize]);
        let normal = (b - a).cross(c - a);
        let area = standing.then(|| normal.length());
        for &i in face {
            surface.normals[i as usize] += area.map_or(normal, |area| {
                surface.positions[i as usize].normalize() * area
            });
        }
    }
    for normal in &mut surface.normals {
        *normal = normal.normalize_or_zero();
    }
}

fn bank_source(
    mesh: &PlanetMesh,
    heights: &[f64],
    left: Source,
    right: Source,
    point: DVec3,
) -> Source {
    let (Source::Terrain(left), Source::Terrain(right)) = (left, right) else {
        unreachable!("bank clipping precedes sea clipping")
    };
    let start = mesh.directions[left] * (1.0 + heights[left]);
    let end = mesh.directions[right] * (1.0 + heights[right]);
    Source::Edge {
        vertices: [u32::try_from(left).unwrap(), u32::try_from(right).unwrap()],
        fraction: ((point - start).dot(end - start) / end.distance_squared(start)).clamp(0.0, 1.0),
    }
}

fn append(surface: &mut RiverSurface, point: DVec3) -> u32 {
    let id =
        u32::try_from(surface.positions.len()).expect("river surface exceeds u32 index format");
    surface.positions.push(point);
    id
}

impl RiverSurface {
    /// Dry outline with the wet face on the left of each directed edge.
    pub(super) fn dry_bank_edges(&self) -> Vec<(u32, u32)> {
        let mut edges = BTreeMap::<_, (usize, (u32, u32))>::new();
        for &[a, b, c] in &self.triangles {
            for (a, b) in [(a, b), (b, c), (c, a)] {
                let edge = edges.entry((a.min(b), a.max(b))).or_insert((0, (a, b)));
                edge.0 += 1;
            }
        }
        edges
            .into_iter()
            .filter_map(|(_, (count, (a, b)))| {
                let left = self.positions[a as usize];
                let right = self.positions[b as usize];
                (count == 1
                    && left.length().min(right.length()) > 1.0 + 1.0e-9
                    && left.distance_squared(right) > 1.0e-18)
                    .then_some((a, b))
            })
            .collect()
    }

    /// # Errors
    /// Rejects invalid or submerged-in-terrain water triangles.
    pub fn validate(&self, mesh: &PlanetMesh, heights: &[f64]) -> Result<(), PlanetError> {
        if self.triangles.len() != self.terrain_faces.len()
            || self.triangles.len() != self.standing_faces.len()
            || self.positions.len() != self.normals.len()
        {
            return Err(PlanetError::InvalidTopology("river surface field lengths"));
        }
        for (face, &terrain_face) in self.triangles.iter().zip(&self.terrain_faces) {
            let [a, b, c] = mesh.triangles[terrain_face]
                .map(|i| mesh.directions[i as usize] * (1.0 + heights[i as usize]));
            let normal = (b - a).cross(c - a).normalize();
            let [wa, wb, wc] = face.map(|i| self.positions[i as usize]);
            if (wb - wa).cross(wc - wa).dot(wa + wb + wc) <= 0.0 {
                return Err(PlanetError::InvalidTopology("inverted river surface"));
            }
            for &i in face {
                let point = self.positions[i as usize];
                if !point.is_finite() || normal.dot(point - a) < -1.0e-9 {
                    return Err(PlanetError::InvalidTopology(
                        "water surface lies below its carved terrain face",
                    ));
                }
            }
        }
        self.validate_banks(mesh, heights)?;
        Ok(())
    }

    fn validate_banks(&self, mesh: &PlanetMesh, heights: &[f64]) -> Result<(), PlanetError> {
        let mut edges = BTreeMap::<_, (usize, usize)>::new();
        for (face, &support) in self.triangles.iter().zip(&self.terrain_faces) {
            for (a, b) in [(face[0], face[1]), (face[1], face[2]), (face[2], face[0])] {
                let entry = edges.entry((a.min(b), a.max(b))).or_insert((0, support));
                entry.0 += 1;
            }
        }
        for ((left, right), (count, support)) in edges {
            if count != 1 {
                continue;
            }
            let left = self.positions[left as usize];
            let right = self.positions[right as usize];
            // Sub-pixel numerical slivers and the sea handoff are not dry banks.
            if left.distance_squared(right) < 1.0e-18
                || (left.length() <= 1.0 + 1.0e-9 && right.length() <= 1.0 + 1.0e-9)
            {
                continue;
            }
            let [a, b, c] = mesh.triangles[support]
                .map(|i| mesh.directions[i as usize] * (1.0 + heights[i as usize]));
            let normal = (b - a).cross(c - a).normalize();
            if normal.dot(left - a).abs() > 1.0e-8 || normal.dot(right - a).abs() > 1.0e-8 {
                return Err(PlanetError::InvalidTopology(
                    "river bank floats above its terrain",
                ));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(clippy::unreadable_literal)] // Seed 2098 at the river-to-lake shore join.
    fn a_spherical_cut_and_a_pinned_bank_corner_share_one_terrain_edge() {
        let mesh = PlanetMesh {
            directions: vec![
                DVec3::new(0.0960623734702103, -0.9157923600094121, 0.38999535093595833),
                DVec3::new(
                    0.07895808947134016,
                    -0.9100168920218837,
                    0.40698264869877077,
                ),
                DVec3::new(0.06947898959197928, -0.9203937561214023, 0.3847700660108764),
            ],
            triangles: vec![[0, 1, 2]],
            radius: 2000.0,
        };
        let spill = 0.0051198296306868675;
        let wet_outside = 0.0051646470536771;
        let mut heights = [
            0.005049025246011071,
            0.00511180594295107,
            0.0051893327088501666,
        ];
        let lakes = [Some(spill), None, None];
        let (surface, _) =
            build_with_lakes(&mesh, &heights, &[spill, wet_outside, heights[2]], &lakes);
        assert_eq!(
            surface.triangles.len(),
            2,
            "both contacts delimit the water"
        );
        for face in &surface.triangles {
            let [a, b, c] = face.map(|id| surface.positions[id as usize]);
            assert!((b - a).cross(c - a).dot(a + b + c) > 1.0e-12);
        }

        heights[2] = spill + 1.0e-12;
        let (surface, _) =
            build_with_lakes(&mesh, &heights, &[spill, wet_outside, heights[2]], &lakes);
        assert_eq!(surface.triangles.len(), 1);
        assert_eq!(
            surface.positions.len(),
            3,
            "near-spill contact reuses the corner"
        );
    }

    #[test]
    fn spherical_lake_meets_terrain_and_shares_an_edge_with_its_outlet() {
        let mesh = PlanetMesh {
            directions: [
                (-0.02, 0.0),
                (0.02, 0.0),
                (0.0, 0.04),
                (-0.06, 0.0),
                (0.0, -0.04),
                (0.06, 0.0),
                (0.10, 0.0),
                (0.20, 0.0),
                (0.30, 0.0),
                (0.20, 0.1),
            ]
            .map(|(x, y)| DVec3::new(x, y, 1.0).normalize())
            .to_vec(),
            triangles: vec![
                [0, 1, 2],
                [0, 2, 3],
                [0, 3, 4],
                [0, 4, 1],
                [1, 4, 5],
                [1, 5, 2],
                [5, 4, 6],
                [5, 6, 2],
                [7, 8, 9],
            ],
            radius: 1000.0,
        };
        let spill = 0.03;
        let heights = [0.02, 0.021, 0.05, 0.05, 0.05, 0.015, 0.05, 0.02, 0.05, 0.05];
        let river = [
            0.035, spill, 0.049, 0.03, 0.049, 0.021, 0.04, 0.019, 0.049, 0.049,
        ];
        let mut lakes = [None; 10];
        lakes[0] = Some(spill);
        let (surface, water) = build_with_lakes(&mesh, &heights, &river, &lakes);

        surface.validate(&mesh, &heights).unwrap();
        assert_eq!(water[0].to_bits(), spill.to_bits());
        assert_eq!(&water[1..], &river[1..]);
        assert!(!surface.terrain_faces.contains(&8));
        let mut edges = BTreeMap::<_, [bool; 2]>::new();
        for (&[a, b, c], &standing) in surface.triangles.iter().zip(&surface.standing_faces) {
            if standing {
                for id in [a, b, c] {
                    let height = surface.positions[id as usize].length() - 1.0;
                    assert!((height - spill).abs() < 1.0e-12);
                }
            }
            for (left, right) in [(a, b), (b, c), (c, a)] {
                edges.entry((left.min(right), left.max(right))).or_default()
                    [usize::from(standing)] = true;
            }
        }
        assert!(edges.values().any(|&kinds| kinds == [true, true]));
    }

    #[test]
    #[allow(clippy::unreadable_literal)] // Exact seed-5 inputs at the bank/sea double clip.
    fn sea_handoff_reuses_a_corner_when_the_second_clip_rounds_to_its_endpoint() {
        let fixtures = [
            (
                [
                    DVec3::new(-0.6238035361360811, 0.4396978623404606, 0.646169434558267),
                    DVec3::new(-0.6239242047544794, 0.4413259721666995, 0.6449418369222205),
                    DVec3::new(-0.6245846280610716, 0.439243731087896, 0.645723615093793),
                ],
                [0.0, 0.0, 0.0004626030184044576],
                [-1e-5, 0.0012856724984619033, 0.0013909072470084131],
            ),
            (
                [
                    DVec3::new(-0.6238118793392275, 0.43969301585688847, 0.6461646779281075),
                    DVec3::new(-0.6238035361360811, 0.4396978623404606, 0.646169434558267),
                    DVec3::new(-0.6239242047544794, 0.4413259721666995, 0.6449418369222205),
                ],
                [4.931674626895699e-6, 0.0, 0.0],
                [4.931674626895699e-6, -1e-5, 0.0012856724984619033],
            ),
        ];
        for (directions, heights, water) in fixtures {
            let mesh = PlanetMesh {
                directions: directions.to_vec(),
                triangles: vec![[0, 1, 2]],
                radius: 2000.0,
            };
            let surface = build(&mesh, &heights, &water);
            assert!(!surface.triangles.is_empty());
            for face in &surface.triangles {
                let [a, b, c] = face.map(|i| surface.positions[i as usize]);
                assert!((b - a).cross(c - a).dot(a + b + c) > 0.0);
            }
        }
    }

    #[test]
    fn exact_bank_contacts_reuse_vertices_without_cracks_or_sliver_faces() {
        let mesh = PlanetMesh {
            directions: vec![
                DVec3::Z,
                DVec3::X,
                DVec3::Y,
                -DVec3::X,
                -DVec3::Y,
                -DVec3::Z,
            ],
            triangles: vec![
                [0, 1, 2],
                [0, 2, 3],
                [0, 3, 4],
                [0, 4, 1],
                [5, 2, 1],
                [5, 3, 2],
                [5, 4, 3],
                [5, 1, 4],
            ],
            radius: 1000.0,
        };
        let surface = build(&mesh, &[0.02; 6], &[0.03, 0.03, 0.02, 0.02, 0.02, 0.02]);
        assert_eq!(
            surface.positions.len(),
            6,
            "bank intersections must reuse terrain corners"
        );
        assert_eq!(surface.triangles.len(), 6);
        surface.validate(&mesh, &[0.02; 6]).unwrap();
        let mut heights = [0.02; 6];
        heights[2] += 2.0e-16;
        let surface = build(&mesh, &heights, &[0.03, 0.03, 0.02, 0.02, 0.02, 0.02]);
        assert_eq!(
            surface.positions.len(),
            6,
            "near-equal bank contacts must also reuse corners"
        );
        surface.validate(&mesh, &heights).unwrap();
    }

    #[test]
    fn fine_fall_triangles_share_nearly_pinned_endpoints_instead_of_opening_a_crack() {
        let mesh = PlanetMesh {
            directions: [
                (-0.0001, 0.0),
                (0.0001, 0.0),
                (0.0, 0.0002),
                (-0.0003, 0.0),
                (0.0, -0.0002),
                (0.0003, 0.0),
            ]
            .map(|(x, y)| DVec3::new(x, y, 1.0).normalize())
            .to_vec(),
            triangles: vec![
                [0, 1, 2],
                [0, 2, 3],
                [0, 3, 4],
                [0, 4, 1],
                [1, 4, 5],
                [1, 5, 2],
            ],
            radius: 1000.0,
        };
        let mut heights = [0.02, 0.02, 0.0203, 0.0203, 0.0203, 0.0203];
        heights[2] += 8.0e-13;
        let surface = build(&mesh, &heights, &[0.0203; 6]);
        assert_eq!(surface.positions.len(), 6);
        assert_eq!(surface.triangles.len(), 6);
        surface.validate(&mesh, &heights).unwrap();
    }

    #[test]
    fn a_surface_above_the_bed_is_rejected_if_its_open_banks_float() {
        let mesh = PlanetMesh {
            directions: vec![
                DVec3::Z,
                DVec3::new(0.01, 0.0, 1.0).normalize(),
                DVec3::new(0.0, 0.01, 1.0).normalize(),
            ],
            triangles: vec![[0, 1, 2]],
            radius: 1000.0,
        };
        let mut surface = RiverSurface {
            positions: mesh.directions.iter().map(|p| p * 1.03).collect(),
            normals: vec![DVec3::Z; 3],
            triangles: vec![[0, 1, 2]],
            terrain_faces: vec![0],
            standing_faces: vec![false],
        };
        assert_eq!(
            surface.validate(&mesh, &[0.02; 3]),
            Err(PlanetError::InvalidTopology(
                "river bank floats above its terrain"
            ))
        );
        for (point, direction) in surface.positions.iter_mut().zip(&mesh.directions) {
            *point = direction * 1.02;
        }
        surface.validate(&mesh, &[0.02; 3]).unwrap();
    }
}
