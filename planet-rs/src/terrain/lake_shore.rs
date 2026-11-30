//! Preserve the original lake grade through subsequent river sculpting.
use super::{feature_index::FeatureIndex, graph::arc};
use crate::{DVec3, PlanetMesh};

// Use the same angular scale as the lake acceptance thresholds and channel
// profiles, independent of the rendered planet radius.
const REFERENCE_RADIUS: f64 = 2000.0;
const PIN_WIDTH: f64 = 4.0 / REFERENCE_RADIUS;
const FEATHER_WIDTH: f64 = 16.0 / REFERENCE_RADIUS;
const HALF_PIN_ALLOWANCE: f64 = 0.5 / REFERENCE_RADIUS;
const UNBOUNDED: [f64; 2] = [f64::NEG_INFINITY, f64::INFINITY];

pub(super) struct LakeShore {
    bounds: Vec<[f64; 2]>,
}

impl LakeShore {
    /// `lake_levels` marks accepted wet vertices. The channel multiplier fades
    /// from zero within the wetted channel to one outside its lateral feather.
    pub(super) fn new(
        mesh: &PlanetMesh,
        heights: &[f64],
        lake_levels: &[Option<f64>],
        channel_weight: impl Fn(DVec3) -> f64,
    ) -> Option<Self> {
        if lake_levels.iter().all(Option::is_none) {
            return None;
        }
        let spans: Vec<_> = mesh
            .triangles
            .iter()
            .filter_map(|face| {
                let ids = face.map(|i| i as usize);
                let level = ids.iter().find_map(|&i| lake_levels[i])?;
                shore_span(mesh, heights, ids, level)
            })
            .collect();
        if spans.is_empty() {
            return None;
        }
        let index = FeatureIndex::new(spans.iter().map(ShoreSpan::bounds));
        let bounds = mesh
            .directions
            .iter()
            .zip(heights)
            .map(|(&point, &height)| {
                let distance = index
                    .at(point)
                    .iter()
                    .map(|&id| spans[id].distance(point))
                    .fold(FEATHER_WIDTH, f64::min);
                if distance >= FEATHER_WIDTH {
                    return UNBOUNDED;
                }
                let t = ((distance - PIN_WIDTH) / (FEATHER_WIDTH - PIN_WIDTH)).clamp(0.0, 1.0);
                let pin = (1.0 - t * t * (3.0 - 2.0 * t)) * channel_weight(point);
                if pin <= 0.0 {
                    return UNBOUNDED;
                }
                // A fixed envelope makes repeated clamps idempotent. Its
                // allowance grows without bound as the pin fades out.
                let allowance = HALF_PIN_ALLOWANCE * (1.0 - pin) / pin;
                [height - allowance, height + allowance]
            })
            .collect();
        Some(Self { bounds })
    }

    pub(super) fn clamp(&self, vertex: usize, target: f64) -> f64 {
        self.bounds
            .get(vertex)
            .map_or(target, |&[lower, upper]| target.clamp(lower, upper))
    }

    pub(super) fn is_protected(&self, vertex: usize) -> bool {
        self.bounds
            .get(vertex)
            .is_some_and(|limit| limit[0].is_finite())
    }
}

fn shore_span(
    mesh: &PlanetMesh,
    heights: &[f64],
    [a, b, c]: [usize; 3],
    level: f64,
) -> Option<ShoreSpan> {
    let mut crossings = [[a, b], [b, c], [c, a]].into_iter().filter_map(|[i, j]| {
        // Read the edge in the same direction from both faces.
        let [first, last] = [i.min(j), i.max(j)];
        let [h0, h1] = [heights[first], heights[last]];
        if (h0 < level) == (h1 < level) {
            return None;
        }
        let fraction = (level - h0) / (h1 - h0);
        if fraction <= 0.0 {
            return Some(mesh.directions[first]);
        }
        if fraction >= 1.0 {
            return Some(mesh.directions[last]);
        }
        // Intersect the radial terrain edge at the lake's spill elevation.
        // With a common water level this matches water_mesh's clearance clip.
        let start = mesh.directions[first] * (1.0 + h0);
        let end = mesh.directions[last] * (1.0 + h1);
        Some(start.lerp(end, fraction).normalize())
    });
    Some(ShoreSpan::new(crossings.next()?, crossings.next()?))
}

struct ShoreSpan {
    ends: [DVec3; 2],
    normal: DVec3,
    angle: f64,
}

impl ShoreSpan {
    fn new(a: DVec3, b: DVec3) -> Self {
        Self {
            ends: [a, b],
            normal: a.cross(b).normalize_or_zero(),
            angle: arc(a, b),
        }
    }

    fn bounds(&self) -> (DVec3, f64) {
        let [a, b] = self.ends;
        ((a + b).normalize(), self.angle * 0.5 + FEATHER_WIDTH)
    }

    fn distance(&self, point: DVec3) -> f64 {
        let [a, b] = self.ends;
        if self.angle > 0.0
            && point.dot(self.normal.cross(a)) >= 0.0
            && point.dot(b.cross(self.normal)) >= 0.0
        {
            point.dot(self.normal).abs().min(1.0).asin()
        } else if point.dot(a) > point.dot(b) {
            arc(point, a)
        } else {
            arc(point, b)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn original_lake_grade_holds_on_both_poles_outside_the_channel() {
        for pole in [DVec3::Y, -DVec3::Y] {
            check_shore_grade(pole);
        }
    }

    fn check_shore_grade(pole: DVec3) {
        let xs = [-24.0, -9.0, -2.0, 2.0, 9.0, 24.0];
        let ys = [-24.0, -8.0, 0.0, 3.0, 8.0, 24.0];
        let level = 0.02;
        let original = |x: f64| level + x * 0.2 / REFERENCE_RADIUS;
        let mut mesh = PlanetMesh {
            directions: Vec::new(),
            triangles: Vec::new(),
            radius: 1000.0,
        };
        let mut heights = Vec::new();
        let mut levels = Vec::new();
        for (row, y) in ys.into_iter().enumerate() {
            for (column, x) in xs.into_iter().enumerate() {
                let offset = DVec3::new(x, 0.0, y) / REFERENCE_RADIUS;
                mesh.directions.push((pole + offset).normalize());
                heights.push(original(x));
                levels.push((x < 0.0).then_some(level));
                if row != 0 && column != 0 {
                    let i = u32::try_from(row * xs.len() + column).unwrap();
                    let stride = u32::try_from(xs.len()).unwrap();
                    mesh.triangles
                        .extend([[i - stride - 1, i - stride, i], [i - stride - 1, i, i - 1]]);
                }
            }
        }
        let shore = LakeShore::new(&mesh, &heights, &levels, |point| {
            let across = point.z.abs().asin() * REFERENCE_RADIUS;
            let t = ((across - 2.0) / 2.0).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        })
        .unwrap();
        let lowered = original(-18.0);
        let raised = original(18.0);
        let vertex = |x: f64, y: f64| {
            let column = xs
                .iter()
                .position(|&value| value.to_bits() == x.to_bits())
                .unwrap();
            let row = ys
                .iter()
                .position(|&value| value.to_bits() == y.to_bits())
                .unwrap();
            row * xs.len() + column
        };
        for x in [-2.0, 2.0] {
            for y in [-8.0, 8.0] {
                let i = vertex(x, y);
                assert!(shore.is_protected(i));
                assert_eq!(shore.clamp(i, lowered).to_bits(), original(x).to_bits());
                assert_eq!(shore.clamp(i, raised).to_bits(), original(x).to_bits());
            }
        }
        for i in [vertex(2.0, 0.0), vertex(24.0, 8.0), heights.len()] {
            assert!(!shore.is_protected(i));
            assert_eq!(shore.clamp(i, lowered).to_bits(), lowered.to_bits());
        }
        for (x, y) in [(9.0, 8.0), (2.0, 3.0)] {
            let i = vertex(x, y);
            let feathered = shore.clamp(i, lowered);
            assert!(lowered < feathered && feathered < original(x));
            assert_eq!(shore.clamp(i, feathered).to_bits(), feathered.to_bits());
        }
    }
}
