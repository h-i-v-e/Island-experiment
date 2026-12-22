//! Last resort for an otherwise cave-free island. Excavate only the approach
//! to an existing hill. The hill itself must already cover the whole passage.
use super::{ISLAND_WORLD_METRES as WORLD, Mesh, Rng, Terrain, Vec2, Vec3, peak::peak_where};
use crate::caves::{CaveOptions, CaveSet, terrain_height};
use std::f32::consts::TAU;

const MAX_CUT: f32 = 10.0;
const MAX_TRIALS: usize = 24;
const FEATHER: f32 = 8.0;

pub(super) fn try_carve(
    seed: u64,
    terrain: &mut Terrain,
    lods: [&mut Mesh; 2],
    caves: &mut CaveSet,
    hazard: &impl Fn(Vec2) -> bool,
) {
    let o = caves.options;
    if o.enabled == 0 || o.maximum_caves == 0 || !caves.caves.is_empty() {
        return;
    }
    let Some(peak) = peak_where(terrain.mesh(), Vec3::Z, |_| true) else {
        return;
    };
    if peak.z * WORLD < o.sea_clearance + o.entrance_height + o.roof_cover {
        return;
    }
    let mut random = Rng::new(seed ^ u64::from(o.seed_offset) ^ 0x4849_4C4C_4341_5645);
    let phase = random.unit() * TAU;
    let mut trials = 0;
    // Work outwards from the summit, trying different sides before moving
    // farther down. Only promising sites get a trial edit and a cave layout.
    for radius in (24..=300).step_by(6) {
        for ray in 0..24 {
            let inward = Vec2::from_angle(phase + ray as f32 * TAU / 24.0);
            let mouth = peak.truncate() * WORLD - inward * radius as f32;
            let Some(cut) = Cut::plan(terrain, mouth, inward, &o) else {
                continue;
            };
            if hazard(mouth / WORLD) {
                continue;
            }
            let Some(patch) = cut.patch(terrain, hazard) else {
                continue;
            };
            for &(index, _, height) in &patch {
                terrain.mesh.vertices[index].z = height;
            }
            if cut.walk_off(terrain, &o)
                && caves.try_carved_entrance(random.next_u64(), terrain, cut.floor, inward, hazard)
            {
                cut.finish(terrain, lods);
                return;
            }
            for (index, original, _) in patch {
                terrain.mesh.vertices[index].z = original;
            }
            trials += 1;
            if trials == MAX_TRIALS {
                return;
            }
        }
    }
}

struct Cut {
    floor: Vec3,
    inward: Vec2,
    half_width: f32,
    landing: f32,
    run: f32,
}

impl Cut {
    fn plan(terrain: &Terrain, mouth: Vec2, inward: Vec2, o: &CaveOptions) -> Option<Self> {
        let landing = o.approach_length.max(6.0) + 2.0;
        let half_width = o.entrance_width * 0.5 + o.side_margin + 2.0;
        let extent = landing + 24.0 + half_width + FEATHER + o.transition_length;
        if mouth.min_element() < extent || mouth.max_element() > WORLD - extent {
            return None;
        }
        let height = terrain_height(terrain, mouth);
        let outlet = terrain_height(terrain, mouth - inward * (landing + 24.0));
        if outlet < o.sea_clearance || height - outlet < 2.0 {
            return None;
        }
        let cover = (o.entrance_height + o.roof_cover + o.broad_amplitude + o.fine_amplitude)
            .max(o.minimum_face_height);
        let shoulder = o.entrance_width * 0.5 + o.side_cover + o.broad_amplitude + o.fine_amplitude;
        let crest = mouth + inward * o.transition_length;
        let roof = [-1.0, -0.5, 0.0, 0.5, 1.0]
            .into_iter()
            .map(|x| terrain_height(terrain, crest + inward.perp() * (shoulder * x)))
            .fold(f32::INFINITY, f32::min);
        // Keep the bench above its natural downhill outlet. A flat island
        // cannot qualify by digging an isolated pit or adding artificial rock.
        let level = (roof - cover - 0.75).min(height - 0.5);
        if level < outlet || height - level > MAX_CUT {
            return None;
        }
        Some(Self {
            floor: mouth.extend(level),
            inward,
            half_width,
            landing,
            run: o.transition_length,
        })
    }

    fn lowered_height(&self, vertex: Vec3) -> Option<f32> {
        let delta = vertex * WORLD - self.floor;
        let along = delta.truncate().dot(self.inward);
        let across = delta.truncate().perp_dot(self.inward).abs();
        let edge = (across - self.half_width) / FEATHER;
        let exit = (-along - self.landing) / 24.0;
        let face = (along / self.run - 0.30) / 0.40;
        let t = edge.max(exit).max(face).max(0.0);
        if t >= 1.0 || delta.z <= 0.0 {
            return None;
        }
        let blend = t * t * (3.0 - 2.0 * t);
        Some((self.floor.z + delta.z * blend) / WORLD)
    }

    // Triangle bins depend only on XY. Editing heights keeps all topology,
    // material indices and the spatial index intact, even during a trial.
    fn patch(
        &self,
        terrain: &Terrain,
        hazard: &impl Fn(Vec2) -> bool,
    ) -> Option<Vec<(usize, f32, f32)>> {
        let centre = self.floor.truncate() / WORLD;
        let reach =
            Vec2::splat((self.landing + 24.0 + self.half_width + FEATHER + self.run) / WORLD);
        let mut affected = Vec::new();
        for face in terrain
            .triangle_index
            .faces_in_bounds(centre - reach, centre + reach)
        {
            let start = 3 * face as usize;
            for &vertex in &terrain.mesh.triangles[start..start + 3] {
                let index = vertex as usize;
                let point = terrain.mesh.vertices[index];
                if let Some(z) = self.lowered_height(point) {
                    if (point.z - z) * WORLD > MAX_CUT {
                        return None;
                    }
                    affected.push((index, point.z, z));
                }
            }
        }
        affected.sort_unstable_by_key(|entry| entry.0);
        affected.dedup_by_key(|entry| entry.0);
        if affected.is_empty()
            || affected
                .iter()
                .any(|&(i, _, _)| hazard(terrain.mesh.vertices[i].truncate()))
        {
            return None;
        }
        Some(affected)
    }

    fn walk_off(&self, terrain: &Terrain, o: &CaveOptions) -> bool {
        let limit = o.approach_slope.to_radians().tan() + o.approach_step;
        [-1.0, 0.0, 1.0].into_iter().all(|side| {
            let start = self.floor.truncate() + self.inward.perp() * side;
            let mut previous = self.floor.z;
            (0..=self.landing as i32 + 26).all(|step| {
                let height = terrain_height(terrain, start - self.inward * step as f32);
                let pass = height >= o.sea_clearance && (height - previous).abs() <= limit;
                previous = height;
                pass
            })
        })
    }

    fn finish(&self, terrain: &mut Terrain, lods: [&mut Mesh; 2]) {
        terrain.mesh.calculate_normals();
        // LOD1/2 consist of subsets of the same XY vertices. Match the cut
        // without re-simplifying the island or moving any locked water edges.
        for mesh in lods {
            for (vertex, normal) in mesh.vertices.iter_mut().zip(&mut mesh.normals) {
                if let Some(height) = self.lowered_height(*vertex) {
                    vertex.z = height;
                    *normal = terrain.sample_normal(vertex.x, vertex.y);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
