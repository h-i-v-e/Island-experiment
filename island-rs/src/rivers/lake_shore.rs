//! A reference to the lake's pregenerated shore, independent of river grading.

use super::{
    Adjacency, ISLAND_WORLD_METRES, Mesh, RiverChannelSettings, RiverNetwork, Vec2, Vec3,
    confluence_connector, smoothstep,
};
use crate::terrain::{SpatialBins, precise_height};

const PIN_WIDTH_METRES: f32 = 4.0;
const FEATHER_WIDTH_METRES: f32 = 16.0;
const CHANNEL_FEATHER_METRES: f32 = 2.0;
const HALF_PIN_ALLOWANCE: f32 = 0.5 / ISLAND_WORLD_METRES;

pub(crate) struct LakeShorePin {
    shores: SpatialBins<[Vec2; 2]>,
    ground: SpatialBins<[Vec3; 3]>,
    reaches: Vec<ChannelReach>,
}

struct ChannelReach {
    vertices: [usize; 2],
    half_widths: [f32; 2],
}

#[derive(Clone, Copy)]
struct ChannelSpan {
    points: [Vec2; 2],
    half_widths: [f32; 2],
}

pub(super) struct ShoreConstraints<'a> {
    pin: &'a LakeShorePin,
    channels: SpatialBins<ChannelSpan>,
}

impl LakeShorePin {
    pub(super) fn new(
        terrain: &Mesh,
        adjacency: &Adjacency,
        network: &RiverNetwork,
        settings: RiverChannelSettings,
    ) -> Option<Self> {
        if network.lakes.lakes.is_empty() {
            return None;
        }
        let mut segments = network.lakes.shore_segments(terrain).peekable();
        segments.peek()?;
        let mut shores = SpatialBins::new();
        for segment in segments {
            let points = segment.map(|point| point * ISLAND_WORLD_METRES);
            let [start, end] = points;
            shores.insert(
                start.min(end) - FEATHER_WIDTH_METRES,
                start.max(end) + FEATHER_WIDTH_METRES,
                points,
            );
        }
        let mut ground = SpatialBins::new();
        for face in terrain.triangles.chunks_exact(3) {
            let triangle = [0, 1, 2].map(|corner| terrain.vertices[face[corner] as usize]);
            let [a, b, c] = triangle.map(|point| point.truncate() * ISLAND_WORLD_METRES);
            let min = a.min(b).min(c);
            let max = a.max(b).max(c);
            if shores.nearby(min, max).next().is_some() {
                ground.insert(min, max, triangle);
            }
        }
        let reaches = channel_reaches(terrain, adjacency, network, settings, &shores);
        Some(Self {
            shores,
            ground,
            reaches,
        })
    }

    pub(super) fn at_channels(&self, terrain: &Mesh) -> ShoreConstraints<'_> {
        let mut channels = SpatialBins::new();
        for reach in &self.reaches {
            let points = reach
                .vertices
                .map(|i| terrain.vertices[i].truncate() * ISLAND_WORLD_METRES);
            let [a, b] = points;
            let padding = reach.half_widths[0].max(reach.half_widths[1]) + CHANNEL_FEATHER_METRES;
            channels.insert_overlapping(
                a.min(b) - padding,
                a.max(b) + padding,
                ChannelSpan {
                    points,
                    half_widths: reach.half_widths,
                },
                &self.shores,
            );
        }
        ShoreConstraints {
            pin: self,
            channels,
        }
    }
}

impl ShoreConstraints<'_> {
    pub(super) fn apply(&self, terrain: &mut Mesh) {
        for point in &mut terrain.vertices {
            point.z = self.height(*point, point.z);
        }
    }

    pub(super) fn height(&self, point: Vec3, target: f32) -> f32 {
        let xy = point.truncate() * ISLAND_WORLD_METRES;
        let distance_squared = self
            .pin
            .shores
            .nearby(xy, xy)
            .map(|&span| distance_to_span(xy, span).0)
            .fold(FEATHER_WIDTH_METRES.powi(2), f32::min);
        if distance_squared >= FEATHER_WIDTH_METRES.powi(2) {
            return target;
        }
        let outside_channel = self
            .channels
            .nearby(xy, xy)
            .map(|span| {
                let (distance, t) = distance_to_span(xy, span.points);
                let [start, end] = span.half_widths;
                let width = (end - start).mul_add(t, start);
                smoothstep((distance.sqrt() - width) / CHANNEL_FEATHER_METRES)
            })
            .fold(1.0, f32::min);
        if outside_channel <= 0.0 {
            return target;
        }
        let shore_progress = (distance_squared.sqrt() - PIN_WIDTH_METRES)
            / (FEATHER_WIDTH_METRES - PIN_WIDTH_METRES);
        let pin = (1.0 - smoothstep(shore_progress)) * outside_channel;
        if pin <= 0.0 {
            return target;
        }
        // A fixed envelope lets successive passes reuse the same pin without
        // compounding the feather. The allowance tends to infinity at the edge.
        let allowance = HALF_PIN_ALLOWANCE * (1.0 - pin) / pin;
        self.pin
            .ground
            .nearby(xy, xy)
            .find_map(|&triangle| precise_height(point.truncate(), triangle))
            .map_or(target, |height| {
                target.clamp(height - allowance, height + allowance)
            })
    }
}

pub(super) fn protected_bank_lift(
    shore: Option<&ShoreConstraints<'_>>,
    point: Vec3,
    target: f32,
) -> f32 {
    shore
        .filter(|_| target > point.z)
        .map_or(target, |shore| target.min(shore.height(point, target)))
}

fn channel_reaches(
    terrain: &Mesh,
    adjacency: &Adjacency,
    network: &RiverNetwork,
    settings: RiverChannelSettings,
    shores: &SpatialBins<[Vec2; 2]>,
) -> Vec<ChannelReach> {
    let mut reaches = Vec::new();
    let near_shore = |vertices: [usize; 2], padding: f32| {
        let [a, b] = vertices.map(|i| terrain.vertices[i].truncate() * ISLAND_WORLD_METRES);
        shores
            .nearby(a.min(b) - padding, a.max(b) + padding)
            .next()
            .is_some()
    };
    let padding = settings.maximum_width * ISLAND_WORLD_METRES + FEATHER_WIDTH_METRES;
    for (index, river) in network.rivers.iter().enumerate() {
        let widths = river.target_half_widths(
            settings.source_width * ISLAND_WORLD_METRES,
            settings.maximum_width * ISLAND_WORLD_METRES,
        );
        for (nodes, widths) in river.nodes.windows(2).zip(widths.windows(2)) {
            let vertices = [nodes[0].vertex, nodes[1].vertex];
            if near_shore(vertices, padding) {
                reaches.push(ChannelReach {
                    vertices,
                    half_widths: [widths[0], widths[1]],
                });
            }
        }
        if let Some((end, join)) = river.nodes.last().zip(network.join_vertices[index])
            && end.vertex != join
        {
            let width = widths.last().copied().unwrap_or_default();
            let path = confluence_connector(network, adjacency, end.vertex, join);
            reaches.extend(path.windows(2).filter_map(|edge| {
                let vertices = [edge[0], edge[1]];
                near_shore(vertices, padding).then_some(ChannelReach {
                    vertices,
                    half_widths: [width; 2],
                })
            }));
        }
    }
    reaches
}

fn distance_to_span(point: Vec2, [start, end]: [Vec2; 2]) -> (f32, f32) {
    let edge = end - start;
    let fraction =
        ((point - start).dot(edge) / edge.length_squared().max(f32::EPSILON)).clamp(0.0, 1.0);
    (point.distance_squared(start.lerp(end, fraction)), fraction)
}

#[cfg(test)]
mod tests {
    use super::super::{
        River, RiverNode,
        lakes::{Lake, Lakes},
    };
    use super::*;

    #[test]
    fn lake_shore_holds_its_grade_and_feathers_around_the_open_channel() {
        let point = |x: f32, y: f32| Vec2::new(1000.0 + x, 1000.0 + y) / ISLAND_WORLD_METRES;
        let height = |x: f32| (40.0 + x * 0.2) / ISLAND_WORLD_METRES;
        let mut terrain = Mesh::default();
        for (row, y) in [-24.0, 0.0, 24.0].into_iter().enumerate() {
            for x in [-24.0, 24.0] {
                terrain.vertices.push(point(x, y).extend(height(x)));
            }
            if row > 0 {
                let a = ((row - 1) * 2) as u32;
                terrain.triangles.extend([a, a + 1, a + 3, a, a + 3, a + 2]);
            }
        }
        let network = RiverNetwork {
            rivers: vec![River {
                nodes: [2, 3]
                    .into_iter()
                    .map(|vertex| RiverNode {
                        vertex,
                        flow: 1,
                        surface: height(0.0),
                        position: terrain.vertices[vertex],
                    })
                    .collect(),
                join: None,
            }],
            join_vertices: vec![None],
            waterfalls: vec![vec![false; 2]],
            river_mesh_ends: vec![None],
            max_flow: 1,
            max_height: height(24.0),
            ocean: vec![false; 6],
            perimeter: vec![false; 6],
            cross_sections: Vec::new(),
            lakes: Lakes {
                lakes: vec![Lake {
                    outlet: 2,
                    level: height(0.0),
                    route: vec![3],
                }],
                vertex_lake: vec![Some(0), None, Some(0), None, Some(0), None],
            },
        };
        let settings = RiverChannelSettings {
            source_width: 4.0 / ISLAND_WORLD_METRES,
            maximum_width: 4.0 / ISLAND_WORLD_METRES,
            ..RiverChannelSettings::default()
        };
        let pin = LakeShorePin::new(&terrain, &terrain.adjacency(), &network, settings).unwrap();
        let shore = pin.at_channels(&terrain);
        // Query at new sub-triangle samples as the final edge-splitting passes do.
        let grade = |x, y, target| shore.height(point(x, y).extend(target), target);
        let lowered = height(-20.0);
        let raised = height(18.0);
        for x in [-2.0, 2.0] {
            for y in [-8.0, 8.0] {
                assert!((grade(x, y, lowered) - height(x)).abs() < 1.0e-7);
                assert!((grade(x, y, raised) - height(x)).abs() < 1.0e-7);
            }
        }
        assert_eq!(grade(1.0, 0.0, lowered).to_bits(), lowered.to_bits());
        assert_eq!(grade(20.0, 8.0, lowered).to_bits(), lowered.to_bits());
        assert!((lowered..height(9.0)).contains(&grade(9.0, 8.0, lowered)));
        assert!((lowered..height(1.0)).contains(&grade(1.0, 3.0, lowered)));
        let feathered = grade(9.0, 8.0, lowered);
        assert_eq!(grade(9.0, 8.0, feathered).to_bits(), feathered.to_bits());
        let low_bank = point(1.0, 3.0).extend(lowered);
        let downstream = lowered - 0.001;
        assert_eq!(
            protected_bank_lift(Some(&shore), low_bank, downstream).to_bits(),
            downstream.to_bits()
        );
    }
}
