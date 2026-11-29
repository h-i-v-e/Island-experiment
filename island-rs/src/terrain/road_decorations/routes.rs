//! Measure the finished dry geometry once, in native metres. Bridge gaps and
//! the path back down a shared trunk do not contribute a second time.
use crate::terrain::roadside_fields::geometry::{bounds, segment_near};
use crate::terrain::{cart_tracks::CartTrackRun, spatial_bins::SpatialBins};
use crate::{Vec2, Vec3};
use std::collections::HashSet;

use super::TRACK_HALF_WIDTH_METRES;

#[derive(Clone, Copy)]
struct Span {
    start: Vec2,
    end: Vec2,
    direction: Vec2,
    distance: f32,
    length: f32,
    portion: usize,
}

pub(super) struct Tracks {
    spans: Vec<Span>,
    index: SpatialBins<usize>,
    pub(super) length: f32,
}

impl Tracks {
    pub(super) fn new(runs: &[CartTrackRun]) -> Self {
        let mut result = Self {
            spans: Vec::new(),
            index: SpatialBins::new(),
            length: 0.,
        };
        let mut seen = HashSet::new();
        let mut portion = 0;
        for run in runs {
            portion += 1;
            for pair in run.points.windows(2) {
                let [a, b] = [pair[0], pair[1]].map(Vec3::from_array);
                let (start, end) = (a.truncate(), b.truncate());
                let Some(direction) = (end - start).try_normalize() else {
                    continue;
                };
                let [ka, kb] = [start, end].map(|p| p.to_array().map(f32::to_bits));
                if !seen.insert((ka.min(kb), ka.max(kb))) {
                    portion += 1;
                    continue;
                }
                let length = a.distance(b);
                let span = Span {
                    start,
                    end,
                    direction,
                    distance: result.length,
                    length,
                    portion,
                };
                result.index.insert(
                    start.min(end) - TRACK_HALF_WIDTH_METRES,
                    start.max(end) + TRACK_HALF_WIDTH_METRES,
                    result.spans.len(),
                );
                result.spans.push(span);
                result.length += length;
            }
        }
        result
    }

    pub(super) fn station(&self, distance: f32) -> Option<(Vec2, Vec2, usize)> {
        if distance < 0. || distance > self.length {
            return None;
        }
        let index = self
            .spans
            .partition_point(|s| s.distance + s.length < distance);
        let span = self.spans.get(index)?;
        Some((
            span.start
                .lerp(span.end, (distance - span.distance) / span.length),
            span.direction,
            span.portion,
        ))
    }

    pub(super) fn intersects(&self, quad: &[Vec2; 4]) -> bool {
        let [min, max] = bounds(quad);
        self.index.nearby(min, max).any(|&i| {
            let span = &self.spans[i];
            segment_near(quad, span.start, span.end, TRACK_HALF_WIDTH_METRES)
        })
    }

    // A ring may depart from either the end face or the outside curb up to
    // one metre inside it. Reserve the entire terminal when either connects.
    pub(super) fn enters_cap(&self, end: Vec2, outward: Vec2, half_width: f32) -> bool {
        let side = outward.perp() * half_width;
        let inner = end - outward * 2.;
        self.intersects(&[inner + side, end + side, end - side, inner - side])
    }
}
