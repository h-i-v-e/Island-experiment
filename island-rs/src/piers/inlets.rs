//! Low-resolution sea-first survey. Only the shortlisted inlets pay for full
//! hull soundings, wall foundations and a trial excavation on the triangle mesh.

use super::{MIN_DEPTH, Survey};
use crate::Vec2;
use std::{cmp::Reverse, collections::BinaryHeap};

const STEP: f32 = 10.;
const OPEN_ROWS: usize = 7;
const SHORTLIST: usize = 24;
const UNREACHED: usize = usize::MAX;

pub(super) struct Landing {
    pub(super) shore: Vec2,
    pub(super) axis: Vec2,
    pub(super) trace: Vec<Vec2>,
}

struct Soundings {
    origin: Vec2,
    width: usize,
    depth: Vec<f32>,
    // The predecessor is always closer to open sea in weighted travel cost.
    parent: Vec<usize>,
    cost: Vec<u32>,
}

struct Candidate {
    shore: Vec2,
    axis: Vec2,
    join: usize,
    score: f32,
}

pub(super) fn survey(
    terrain: &Survey<'_, impl Fn(Vec2) -> Option<f32>>,
    preferred_x: f32,
    landing_allowed: &impl Fn(Vec2) -> bool,
) -> Vec<Landing> {
    let Some(mut grid) = Soundings::sample(terrain) else {
        return Vec::new();
    };
    grid.flood_sea();
    let mut sites = grid.candidates(terrain, preferred_x, landing_allowed);
    sites.sort_by(|a, b| b.score.total_cmp(&a.score));
    // Explore separate reaches before spending the budget sliding along a bank.
    let mut selected: Vec<Landing> = Vec::new();
    for spacing in [85., 20.] {
        for site in &sites {
            if selected
                .iter()
                .any(|s| s.shore.distance(site.shore) < spacing)
            {
                continue;
            }
            selected.push(Landing {
                shore: site.shore,
                axis: site.axis,
                trace: grid.trace(site.join),
            });
            if selected.len() == SHORTLIST {
                return selected;
            }
        }
    }
    selected
}

impl Soundings {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn sample(terrain: &Survey<'_, impl Fn(Vec2) -> Option<f32>>) -> Option<Self> {
        let [origin, max] = terrain.bounds;
        let size = ((max - origin) / STEP).floor();
        if !size.is_finite() || size.min_element() < 15. || size.max_element() > 512. {
            return None;
        }
        let width = size.x as usize + 1;
        let count = width * (size.y as usize + 1);
        let mut grid = Self {
            origin,
            width,
            depth: Vec::with_capacity(count),
            parent: vec![UNREACHED; count],
            cost: vec![u32::MAX; count],
        };
        for i in 0..count {
            let depth = terrain
                .height(grid.point(i))
                .map_or(f32::NAN, |h| terrain.sea_level - h);
            grid.depth.push(depth);
        }
        Some(grid)
    }

    #[allow(clippy::cast_precision_loss)]
    fn point(&self, i: usize) -> Vec2 {
        self.origin + STEP * Vec2::new((i % self.width) as f32, (i / self.width) as f32)
    }

    fn index(&self, point: Vec2) -> Option<usize> {
        let cell = ((point - self.origin) / STEP).round().as_ivec2();
        let (x, y) = (usize::try_from(cell.x).ok()?, usize::try_from(cell.y).ok()?);
        (x < self.width && y < self.depth.len() / self.width).then(|| y * self.width + x)
    }

    fn neighbours(&self, i: usize) -> impl Iterator<Item = usize> {
        let x = i % self.width;
        [
            (x > 0).then(|| i - 1),
            (x + 1 < self.width).then_some(i + 1),
            i.checked_sub(self.width),
            (i + self.width < self.depth.len()).then_some(i + self.width),
        ]
        .into_iter()
        .flatten()
    }

    // Land must connect to the back of the section. Offshore islands may
    // provide shelter but cannot be selected as the mainland landing.
    fn mainland(&self) -> Vec<bool> {
        let mut seen = vec![false; self.depth.len()];
        let mut stack = Vec::new();
        for (i, attached) in seen.iter_mut().enumerate().rev().take(self.width) {
            if self.depth[i] <= 0. {
                *attached = true;
                stack.push(i);
            }
        }
        while let Some(i) = stack.pop() {
            for next in self.neighbours(i) {
                if !seen[next] && self.depth[next] <= 0. {
                    seen[next] = true;
                    stack.push(next);
                }
            }
        }
        seen
    }

    fn flood_sea(&mut self) {
        let w = self.width;
        // A wet centreline alone could slip through a slit in a headland.
        // Charge for shoals across the beam. Dry or missing samples block it.
        let mut penalty = vec![u32::MAX; self.depth.len()];
        for (i, p) in penalty
            .iter_mut()
            .enumerate()
            .take(self.depth.len() - w)
            .skip(w)
        {
            if i % w < 3 || i % w + 3 >= w {
                continue;
            }
            let mut deficit = 0.;
            let clear = [i - w, i, i + w].into_iter().all(|row| {
                self.depth[row - 1..=row + 1].iter().all(|&d| {
                    deficit += (MIN_DEPTH - d).max(0.);
                    d > 0.
                })
            });
            if clear {
                #[allow(clippy::cast_sign_loss, clippy::cast_possible_truncation)]
                let shoal = (deficit * 2.).round() as u32;
                *p = shoal;
            }
        }
        let mut frontier = BinaryHeap::new();
        for x in 3..w - 3 {
            let start = OPEN_ROWS * w + x;
            if !(0..=OPEN_ROWS).all(|y| {
                let i = y * w + x;
                self.depth[i - 1..=i + 1].iter().all(|&d| d >= MIN_DEPTH)
            }) || penalty[start] == u32::MAX
            {
                continue;
            }
            self.cost[start] = 0;
            self.parent[start] = start;
            frontier.push(Reverse((0, start)));
        }
        while let Some(Reverse((cost, i))) = frontier.pop() {
            if self.cost[i] != cost {
                continue;
            }
            for row in [i - w, i, i + w] {
                for next in row - 1..=row + 1 {
                    if next < OPEN_ROWS * w || penalty[next] == u32::MAX {
                        continue;
                    }
                    let diagonal = row != i && row != next;
                    if diagonal && (penalty[row] == u32::MAX || penalty[i + next - row] == u32::MAX)
                    {
                        continue;
                    }
                    let distance = if diagonal { 14 } else { 10 };
                    let effort = cost + distance + penalty[next];
                    if effort < self.cost[next] {
                        self.cost[next] = effort;
                        self.parent[next] = i;
                        frontier.push(Reverse((effort, next)));
                    }
                }
            }
        }
    }

    fn trace(&self, mut i: usize) -> Vec<Vec2> {
        let mut points = vec![self.point(i)];
        while self.parent[i] != i {
            i = self.parent[i];
            points.push(self.point(i));
        }
        points.extend((1..=OPEN_ROWS).map(|step| self.point(i - step * self.width)));
        points
    }

    fn candidates(
        &self,
        terrain: &Survey<'_, impl Fn(Vec2) -> Option<f32>>,
        preferred_x: f32,
        allowed: &impl Fn(Vec2) -> bool,
    ) -> Vec<Candidate> {
        let mut sites = Vec::new();
        for (i, land) in self.mainland().into_iter().enumerate() {
            if !land {
                continue;
            }
            for wet in self.neighbours(i).filter(|&n| self.depth[n] > 0.) {
                let mut shore = self.point(wet);
                let mut dry = self.point(i);
                for _ in 0..10 {
                    let p = dry.midpoint(shore);
                    if terrain.height(p).is_some_and(|h| h < terrain.sea_level) {
                        shore = p;
                    } else {
                        dry = p;
                    }
                }
                if !allowed(shore) {
                    continue;
                }
                if let Some(site) = self.site(shore, preferred_x) {
                    sites.push(site);
                }
            }
        }
        sites
    }

    fn site(&self, shore: Vec2, preferred_x: f32) -> Option<Candidate> {
        // Average the local shoreline normal over the width of the two walls.
        let mut normal = Vec2::ZERO;
        for angle in 0_i16..24 {
            let ray = Vec2::from_angle((f32::from(angle) * 15.).to_radians());
            let i = self.index(shore + ray * 40.)?;
            if self.depth[i] > 0. {
                normal += ray;
            }
        }
        let normal = normal.try_normalize()?;
        let mut best = None;
        for angle in -6_i16..=6 {
            let axis = Vec2::from_angle((f32::from(angle) * 15.).to_radians()).rotate(Vec2::NEG_Y);
            if axis.dot(normal) < 0.76 {
                continue;
            }
            let Some(join) = self.index(shore + axis * 140.) else {
                continue;
            };
            if self.parent[join] == UNREACHED {
                continue;
            }
            let across = axis.perp();
            let clear = [40., 75., 105.].into_iter().all(|distance| {
                let width = if distance > 90. { 18. } else { 35. };
                [-width, 0., width].into_iter().all(|x| {
                    self.index(shore + axis * distance + across * x)
                        .is_some_and(|i| self.depth[i] > 0.)
                })
            });
            if !clear {
                continue;
            }
            let basin = shore + axis * 75.;
            // A berth facing straight across a bay can see the opposite bank
            // yet still have an open line to the swell along the inlet.
            let shelter = self
                .shelter(basin, normal)
                .min(self.shelter(basin, Vec2::NEG_Y));
            // A straight open beach belongs to the existing town/shore search.
            if shelter < 0.10 {
                continue;
            }
            let side_room = (shore.x - self.origin.x).min(self.point(self.width - 1).x - shore.x);
            let inland = shore.y - self.origin.y;
            let alignment = axis.dot(normal);
            #[allow(clippy::cast_precision_loss)]
            let detour = (self.cost[join] as f32 - inland).max(0.);
            let rank = inland + shelter * 750. + alignment * 160.
                - axis.y * 65.
                - detour * 0.25
                - (shore.x - preferred_x).abs() * 0.09
                - (140. - side_room).max(0.);
            if best.as_ref().is_none_or(|b: &Candidate| rank > b.score) {
                best = Some(Candidate {
                    shore,
                    axis,
                    join,
                    score: rank,
                });
            }
        }
        best
    }

    // Look out from the turning basin. Headlands cutting across the mouth
    // count more than land abeam or a distant coast. Missing tiles are open.
    fn shelter(&self, centre: Vec2, normal: Vec2) -> f32 {
        let mut blocked = 0.;
        for angle in -8_i16..=8 {
            let ray = Vec2::from_angle((f32::from(angle) * 10.).to_radians()).rotate(normal);
            let weight = 1. - f32::from(angle.abs()) / 16.;
            for step in 1_i16..=70 {
                let Some(i) = self.index(centre + ray * (f32::from(step) * STEP)) else {
                    break;
                };
                if self.depth[i] <= 0. {
                    blocked += weight * (1. - f32::from(step) / 120.);
                    break;
                }
            }
        }
        blocked / 12.5
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOUNDS: [Vec2; 2] = [Vec2::ZERO, Vec2::new(900., 850.)];

    fn sites(height: &impl Fn(Vec2) -> Option<f32>) -> Vec<Landing> {
        survey(
            &Survey {
                bounds: BOUNDS,
                sea_level: 0.,
                sample: height,
            },
            450.,
            &|_| true,
        )
    }

    #[test]
    fn traces_an_inlet_behind_an_island_from_the_open_edge() {
        let coast = |p: Vec2| {
            let inlet = (190. ..=560.).contains(&p.x) && p.y < 730.;
            let island = (300. ..=500.).contains(&p.x) && (180. ..=340.).contains(&p.y);
            Some(if island || (p.y >= 390. && !inlet) {
                4.
            } else {
                -12.
            })
        };
        let first = sites(&coast);
        let site = &first[0];
        assert!(site.shore.y > 700., "{}", site.shore);
        assert!(site.axis.dot(Vec2::NEG_Y) > 0.8);
        assert!(site.trace.iter().all(|p| coast(*p).unwrap() < 0.));
        assert!(site.trace.last().unwrap().y.abs() < 0.001);
        assert_eq!(sites(&coast)[0].trace, site.trace);
        assert!(first.iter().all(|s| s.shore.y >= 389.));
    }

    #[test]
    fn shoals_are_possible_but_lakes_and_missing_terrain_are_not() {
        let shore = |p: Vec2, bar: Option<f32>| {
            if (305. ..=335.).contains(&p.y) {
                bar
            } else if p.y > 350. && (!(190. ..=550.).contains(&p.x) || p.y >= 740.) {
                Some(5.)
            } else {
                Some(-12.)
            }
        };
        let shallow = sites(&|p| shore(p, Some(-3.)));
        assert!(shallow[0].shore.y > 700., "{}", shallow[0].shore);
        for obstruction in [Some(0.), Some(5.), None] {
            assert!(sites(&|p| shore(p, obstruction)).is_empty());
        }
    }

    #[test]
    fn long_exposed_beach_stays_with_the_settlement_survey() {
        assert!(sites(&|p| Some((p.y - 450.) * 0.16)).is_empty());
    }
}
