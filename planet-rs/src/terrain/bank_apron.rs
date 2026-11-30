//! Taper dry river shoulders without moving the clipped water contact.
use super::{feature_index::FeatureIndex, graph::arc, water_mesh::RiverSurface};
use crate::{DVec3, PlanetMesh};

const CUT_SLOPE: f64 = 1.2;
// A normalized profile scales with Planet's terrain and lake shores.
const REFERENCE_RADIUS: f64 = 2000.0;
const FULL_WIDTH: f64 = 2.0 / REFERENCE_RADIUS;
const BLEND_WIDTH: f64 = 8.0 / REFERENCE_RADIUS;
const MAX_CUT: f64 = 3.0 / REFERENCE_RADIUS;

pub(super) struct Limits<'a> {
    pub water: &'a mut [f64],
    pub receivers: &'a [Option<usize>],
    pub upstream_banks: &'a [(usize, usize)],
    pub shore_height: &'a dyn Fn(usize, f64) -> f64,
}

pub(super) fn soften(
    mesh: &PlanetMesh,
    heights: &mut [f64],
    soil: &mut [f64],
    surface: &RiverSurface,
    limits: Limits<'_>,
    protected: impl Fn(DVec3) -> bool,
) {
    let Limits {
        water,
        receivers,
        upstream_banks,
        shore_height,
    } = limits;
    let spans: Vec<_> = surface
        .dry_bank_edges()
        .into_iter()
        .filter_map(|(a, b)| Contact::new([a, b].map(|i| surface.positions[i as usize])))
        .filter(|contact| !contact.points.into_iter().any(&protected))
        .collect();
    if spans.is_empty() {
        return;
    }

    let mut fixed = vec![false; heights.len()];
    for &face in &surface.terrain_faces {
        for vertex in mesh.triangles[face] {
            // Some banks were already monotone and use fractional contacts.
            // Preserve their supporting triangle as well as the wet vertices.
            fixed[vertex as usize] = true;
        }
    }
    let index = FeatureIndex::new(spans.iter().map(|span| span.bounds(BLEND_WIDTH)));
    let mut floors: Vec<_> = receivers
        .iter()
        .map(|&receiver| receiver.map_or(0.0, |to| heights[to].next_up()).max(1.0e-9))
        .collect();
    for &(down, up) in upstream_banks {
        floors[up] = floors[up].max(heights[down]);
    }
    for (i, ((height, soil), &point)) in heights
        .iter_mut()
        .zip(soil)
        .zip(&mesh.directions)
        .enumerate()
    {
        if fixed[i] || water[i] > *height || *height <= floors[i] {
            continue;
        }
        let Some((distance, contact_height)) = index
            .at(point)
            .iter()
            .filter_map(|&id| spans[id].dry_distance(point))
            .filter(|&(distance, _)| distance < BLEND_WIDTH)
            .min_by(|a, b| a.0.total_cmp(&b.0))
        else {
            continue;
        };
        let blend = ((distance - FULL_WIDTH) / (BLEND_WIDTH - FULL_WIDTH)).clamp(0.0, 1.0);
        let weight = 1.0 - blend * blend * (3.0 - 2.0 * blend);
        let target = CUT_SLOPE.mul_add(distance, contact_height);
        let cut = (*height - target).clamp(0.0, MAX_CUT);
        if cut <= 0.0 || protected(point) {
            continue;
        }
        let lowered = shore_height(i, *height - cut * weight)
            .max(floors[i])
            .min(*height);
        let removed = *height - lowered;
        // The extrapolated field sits just below unwatered terrain. Carry it
        // down with the dry shoulder so the cut cannot create a water face.
        water[i] -= removed;
        *soil = (*soil - removed).max(0.0);
        *height = lowered;
    }
}

struct Contact {
    points: [DVec3; 2],
    heights: [f64; 2],
    wet_side: DVec3,
    length: f64,
}

impl Contact {
    fn new(points: [DVec3; 2]) -> Option<Self> {
        let [a, b] = points.map(DVec3::normalize);
        let length = arc(a, b);
        (length > 1.0e-9).then_some(Self {
            points: [a, b],
            heights: points.map(|point| point.length() - 1.0),
            wet_side: a.cross(b).normalize_or_zero(),
            length,
        })
    }

    fn bounds(&self, padding: f64) -> (DVec3, f64) {
        let [a, b] = self.points;
        ((a + b).normalize(), self.length * 0.5 + padding)
    }

    fn dry_distance(&self, point: DVec3) -> Option<(f64, f64)> {
        let side = point.dot(self.wet_side);
        if side >= 0.0 {
            return None;
        }
        let [a, b] = self.points;
        let along = point.dot(self.wet_side.cross(a)).atan2(point.dot(a));
        let (distance, fraction) = if (0.0..=self.length).contains(&along) {
            (side.abs().min(1.0).asin(), along / self.length)
        } else if point.dot(a) > point.dot(b) {
            (arc(point, a), 0.0)
        } else {
            (arc(point, b), 1.0)
        };
        let [start, end] = self.heights;
        Some((distance, (end - start).mul_add(fraction, start)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terrain::water_mesh;

    #[test]
    #[allow(clippy::float_cmp)] // Contacts and protected ground must remain bit-for-bit stable.
    fn dry_taper_preserves_the_clipped_surface_and_hydraulic_constraints_at_both_poles() {
        for pole in [1.0, -1.0] {
            let radius = REFERENCE_RADIUS;
            let width = 6;
            let elevation = [8.0, 10.0, 14.0, 18.0, 19.0, 20.0];
            let mut mesh = PlanetMesh {
                directions: Vec::new(),
                triangles: Vec::new(),
                radius: 1000.0,
            };
            let mut heights = Vec::new();
            let mut water = Vec::new();
            for row in 0..5 {
                for (x, height) in [-2.0, 0.0, 1.0, 5.0, 6.0, 12.0].into_iter().zip(elevation) {
                    let height = if row == 2 && x == 12.0 { 17.5 } else { height };
                    mesh.directions.push(
                        DVec3::new(x / radius, f64::from(row) * 5.0 / radius, pole).normalize(),
                    );
                    heights.push(height / radius);
                    water.push(if x <= 0.0 { 10.0 } else { height - 0.01 } / radius);
                }
            }
            for row in 0..4 {
                for col in 0..(width - 1) {
                    let a = row * width + col;
                    let b = a + width;
                    mesh.triangles
                        .extend([[a, a + 1, b], [b, a + 1, b + 1]].map(|mut face| {
                            if pole < 0.0 {
                                face.swap(1, 2);
                            }
                            face
                        }));
                }
            }
            let count = heights.len();
            let mut soil = vec![5.0 / radius; count];
            let before = heights.clone();
            let before_surface = water_mesh::build(&mesh, &heights, &water);
            let mut receivers = vec![None; count];
            receivers[15] = Some(17);
            soften(
                &mesh,
                &mut heights,
                &mut soil,
                &before_surface,
                Limits {
                    water: &mut water,
                    receivers: &receivers,
                    upstream_banks: &[(3, 9)],
                    shore_height: &|i, target| if i == 20 { before[i] } else { target },
                },
                |direction| direction == mesh.directions[16],
            );
            assert!((heights[14] * radius - 11.2).abs() < 0.001);
            assert!((heights[21] * radius - 17.0).abs() < 0.001);
            assert!(heights[15] > heights[17] && (heights[15] * radius - 17.5).abs() < 0.001);
            assert!((soil[14] * radius - 2.2).abs() < 0.001);
            assert_eq!(water_mesh::build(&mesh, &heights, &water), before_surface);
            for i in [9, 12, 13, 16, 17, 20] {
                assert_eq!(heights[i], before[i]);
            }
        }
    }
}
