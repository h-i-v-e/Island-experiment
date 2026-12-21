#[cfg(test)]
use super::Vec3;
use super::{
    EdgeSplitStencil, GeologyField, ISLAND_WORLD_METRES, Mesh, NewVertexStencil, Terrain,
    TessellationResult, Vec2, Vec4,
};

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SurfaceMaterial {
    pub(super) deposited_depth: Vec<f32>,
    pub(super) bedrock_hardness: Vec<f32>,
    sea_proximity: Vec<f32>,
    submerged_river_carve: Option<Vec<f32>>,
    pub(super) coastal_strip: Option<super::coastal_strip::CoastalStripField>,
}

impl SurfaceMaterial {
    pub(crate) const fn is_coastal(&self) -> bool {
        self.coastal_strip.is_some()
    }

    pub(crate) fn empty(vertex_count: usize) -> Self {
        Self {
            deposited_depth: vec![0.0; vertex_count],
            bedrock_hardness: vec![0.0; vertex_count],
            sea_proximity: vec![0.0; vertex_count],
            submerged_river_carve: None,
            coastal_strip: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn coastal_for_test(vertex_count: usize) -> Self {
        let mut material = Self::empty(vertex_count);
        material.coastal_strip = Some(super::coastal_strip::CoastalStripField {
            seed: 42,
            terrain: super::IslandOptions::default(),
            options: super::CoastalStripOptions::default(),
        });
        material
    }

    pub(crate) fn tessellate_incident_to(
        &self,
        terrain: &mut Mesh,
        selected: &[bool],
    ) -> Vec<NewVertexStencil> {
        if self.coastal_strip.is_some() {
            terrain.tessellate_incident_preserving_boundary(selected)
        } else {
            terrain.tessellate_incident_to(selected)
        }
    }

    pub(crate) fn is_pinned(&self, position: super::Vec3) -> bool {
        self.coastal_strip.is_some() && super::coastal_strip::CoastalStripField::is_pinned(position)
    }

    pub(crate) fn constrain_height_plane(
        &self,
        terrain: &mut Mesh,
        height: f32,
    ) -> crate::mesh::HeightConstraintResult {
        if self.coastal_strip.is_some() {
            terrain.constrain_coastal_height_plane(height)
        } else {
            terrain.constrain_height_plane(height)
        }
    }

    pub(crate) fn set_sea_proximity(&mut self, values: Vec<f32>) {
        debug_assert_eq!(values.len(), self.deposited_depth.len());
        self.sea_proximity = values;
    }

    pub(crate) fn submerged_river_carves_mut(&mut self) -> &mut [f32] {
        let vertex_count = self.deposited_depth.len();
        self.submerged_river_carve
            .get_or_insert_with(|| vec![0.0; vertex_count])
    }

    pub(crate) fn initialize_geology(&mut self, mesh: &Mesh, geology: GeologyField) {
        debug_assert_eq!(self.bedrock_hardness.len(), mesh.vertices.len());
        self.bedrock_hardness
            .iter_mut()
            .zip(&mesh.vertices)
            .for_each(|(hardness, vertex)| *hardness = geology.hardness(vertex.truncate()));
    }

    pub(super) fn initialize_soil(&mut self, mesh: &Mesh, depth_metres: f32) {
        let depth = depth_metres / super::ISLAND_WORLD_METRES;
        self.deposited_depth
            .iter_mut()
            .zip(&mesh.vertices)
            .for_each(|(soil, vertex)| *soil = if vertex.z > 0.0 { depth } else { 0.0 });
    }

    pub(crate) fn depths(&self) -> &[f32] {
        &self.deposited_depth
    }

    pub(crate) fn depths_mut(&mut self) -> &mut [f32] {
        &mut self.deposited_depth
    }

    pub(crate) fn sea_proximities(&self) -> &[f32] {
        &self.sea_proximity
    }

    pub(crate) fn submerged_river_carves(&self) -> Option<&[f32]> {
        self.submerged_river_carve.as_deref()
    }

    pub(crate) fn hardnesses(&self) -> &[f32] {
        &self.bedrock_hardness
    }

    pub(super) fn into_tessellated(
        mut self,
        source: &Mesh,
        tessellation: TessellationResult,
    ) -> (Mesh, Self) {
        let old_volume = self.volume(source);
        self.extend_after_tessellation(old_volume, &tessellation.mesh, &tessellation.new_vertices);
        (tessellation.mesh, self)
    }

    pub(crate) fn volume(&self, mesh: &Mesh) -> f64 {
        debug_assert_eq!(self.deposited_depth.len(), mesh.vertices.len());
        mesh.triangles
            .chunks_exact(3)
            .map(|triangle| {
                let [a, b, c] = [
                    mesh.vertices[triangle[0] as usize].truncate(),
                    mesh.vertices[triangle[1] as usize].truncate(),
                    mesh.vertices[triangle[2] as usize].truncate(),
                ];
                let third_area = f64::from((b - a).perp_dot(c - a).abs() / 6.0);
                let depth = triangle
                    .iter()
                    .map(|&vertex| f64::from(self.deposited_depth[vertex as usize].max(0.0)))
                    .sum::<f64>();
                third_area * depth
            })
            .sum()
    }

    pub(crate) fn extend_after_tessellation(
        &mut self,
        old_volume: f64,
        mesh: &Mesh,
        stencils: &[NewVertexStencil],
    ) {
        let old_vertex_count = self.deposited_depth.len();
        self.deposited_depth.reserve(stencils.len());
        self.bedrock_hardness.reserve(stencils.len());
        self.sea_proximity.reserve(stencils.len());
        if let Some(values) = &mut self.submerged_river_carve {
            values.reserve(stencils.len());
        }
        for stencil in stencils {
            debug_assert_eq!(stencil.vertex as usize, self.deposited_depth.len());
            let count = usize::from(stencil.count);
            debug_assert!((3..=4).contains(&count));
            debug_assert!(
                stencil.surrounding[..count]
                    .iter()
                    .all(|&vertex| (vertex as usize) < old_vertex_count)
            );
            let depth = stencil.surrounding[..count]
                .iter()
                .map(|&vertex| self.deposited_depth[vertex as usize])
                .sum::<f32>()
                / count as f32;
            let hardness = stencil.surrounding[..count]
                .iter()
                .map(|&vertex| self.bedrock_hardness[vertex as usize])
                .sum::<f32>()
                / count as f32;
            let sea_proximity = stencil.surrounding[..count]
                .iter()
                .map(|&vertex| self.sea_proximity[vertex as usize])
                .sum::<f32>()
                / count as f32;
            self.deposited_depth.push(depth.max(0.0));
            self.bedrock_hardness.push(hardness.clamp(0.0, 1.0));
            self.sea_proximity.push(sea_proximity.clamp(0.0, 1.0));
            if let Some(values) = &mut self.submerged_river_carve {
                let submerged_river_carve = stencil.surrounding[..count]
                    .iter()
                    .map(|&vertex| values[vertex as usize])
                    .sum::<f32>()
                    / count as f32;
                values.push(submerged_river_carve.clamp(0.0, 1.0));
            }
        }
        debug_assert_eq!(self.deposited_depth.len(), mesh.vertices.len());
        debug_assert_eq!(self.bedrock_hardness.len(), mesh.vertices.len());
        debug_assert_eq!(self.sea_proximity.len(), mesh.vertices.len());
        debug_assert!(
            self.submerged_river_carve
                .as_ref()
                .is_none_or(|values| values.len() == mesh.vertices.len())
        );
        self.rescale_to_volume(mesh, old_volume);
    }

    pub(crate) fn extend_after_edge_splits(&mut self, stencils: &[EdgeSplitStencil]) {
        self.deposited_depth.reserve(stencils.len());
        self.bedrock_hardness.reserve(stencils.len());
        self.sea_proximity.reserve(stencils.len());
        if let Some(values) = &mut self.submerged_river_carve {
            values.reserve(stencils.len());
        }
        for stencil in stencils {
            debug_assert_eq!(stencil.vertex as usize, self.deposited_depth.len());
            let [a, b] = stencil.edge.map(|vertex| vertex as usize);
            let t = stencil.interpolation;
            self.deposited_depth.push(
                (self.deposited_depth[b] - self.deposited_depth[a])
                    .mul_add(t, self.deposited_depth[a]),
            );
            self.bedrock_hardness.push(
                (self.bedrock_hardness[b] - self.bedrock_hardness[a])
                    .mul_add(t, self.bedrock_hardness[a]),
            );
            self.sea_proximity.push(
                (self.sea_proximity[b] - self.sea_proximity[a]).mul_add(t, self.sea_proximity[a]),
            );
            if let Some(values) = &mut self.submerged_river_carve {
                values.push((values[b] - values[a]).mul_add(t, values[a]));
            }
        }
    }

    pub(crate) fn rescale_to_volume(&mut self, mesh: &Mesh, target_volume: f64) {
        debug_assert_eq!(self.deposited_depth.len(), mesh.vertices.len());
        if target_volume <= f64::EPSILON {
            self.deposited_depth.fill(0.0);
            return;
        }
        let provisional = self.volume(mesh);
        if provisional <= f64::EPSILON {
            debug_assert!(false, "positive loose volume vanished during mesh mutation");
            return;
        }
        let scale = (target_volume / provisional) as f32;
        self.deposited_depth
            .iter_mut()
            .for_each(|depth| *depth = (*depth * scale).max(0.0));
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct TerrainMaterialField {
    pub(super) values: Vec<Vec4>,
}

impl TerrainMaterialField {
    pub(super) fn from_surface(
        material: &SurfaceMaterial,
        river_bed: &[bool],
        forced_rock: &[bool],
    ) -> Self {
        debug_assert_eq!(material.hardnesses().len(), material.depths().len());
        debug_assert_eq!(material.sea_proximity.len(), material.depths().len());
        debug_assert_eq!(river_bed.len(), material.depths().len());
        debug_assert_eq!(forced_rock.len(), material.depths().len());
        let values = material
            .hardnesses()
            .iter()
            .zip(material.depths())
            .zip(&material.sea_proximity)
            .zip(river_bed)
            .zip(forced_rock)
            .map(
                |((((&hardness, &depth), &sea_proximity), &is_river_bed), &is_forced_rock)| {
                    let cover = (depth / 0.002).clamp(0.0, 1.0);
                    let cover = cover * cover * (3.0 - 2.0 * cover);
                    let river_bed = if is_river_bed { 1.0 } else { 0.0 };
                    if is_forced_rock {
                        Vec4::new(1.0, 0.0, river_bed, sea_proximity)
                    } else {
                        Vec4::new(hardness.clamp(0.0, 1.0), cover, river_bed, sea_proximity)
                    }
                },
            )
            .collect();
        Self { values }
    }

    pub(super) fn sample(&self, terrain: &Terrain, point: Vec2) -> Vec4 {
        sample_vertex_field(terrain, point, |vertex| self.values[vertex])
    }

    pub(super) fn sample_surface_weights(
        &self,
        terrain: &Terrain,
        point: Vec2,
        atlas_soil_deficit: bool,
    ) -> Vec4 {
        const FULL_GRASS_WEAR: f32 = 0.8;
        const WORN_GRASS_WEIGHT: f32 = 0.5;
        let mut result = sample_vertex_field(terrain, point, |vertex| {
            let mesh = terrain.mesh();
            let mut weights = surface_weights(
                self.values[vertex],
                mesh.normals.get(vertex).map_or(1., |normal| normal.z),
                mesh.vertices[vertex].z * ISLAND_WORLD_METRES,
            );
            let disturbance = terrain.ground_disturbance(vertex);
            if atlas_soil_deficit {
                weights.x = 1. - self.values[vertex].y;
            } else {
                weights.x += (1. - weights.x) * disturbance;
            }
            // Near half weight, the shared terrain and grass shaders break the
            // cover into clumps. Sparse ground keeps its lower natural weight.
            let grass_wear = (disturbance / FULL_GRASS_WEAR).min(1.);
            weights.y = weights.y.min(1. - (1. - WORN_GRASS_WEIGHT) * grass_wear);
            weights.w *= 1. - disturbance;
            weights
        });
        if result.z > 0. && result.z < 1. && self.on_wet_edge(terrain, point) {
            result.z = 1.;
            result.y = 0.;
        }
        result
    }

    // Rounding an edge cut to f32 can put it just inside a very thin dry
    // triangle. Match the exact cut instead of widening the bank by a tolerance.
    fn on_wet_edge(&self, terrain: &Terrain, point: Vec2) -> bool {
        let Some((corners, _)) =
            super::sampling::precise_triangle(terrain.mesh(), &terrain.triangle_index, point)
        else {
            return false;
        };
        let mut wet = corners
            .into_iter()
            .filter(|&i| self.values[i].z >= 1.)
            .map(|i| terrain.mesh().vertices[i]);
        let (Some(a), Some(b)) = (wet.next(), wet.next()) else {
            return false;
        };
        wet.next().is_some()
            || (0..2).any(|axis| {
                let cut = point[axis];
                cut > a[axis].min(b[axis])
                    && cut < a[axis].max(b[axis])
                    && crate::mesh::tile_cut(a, b, axis, cut).truncate() == point
            })
    }

    pub(super) fn suppress_grass_at_vertices(&mut self, vertices: &[u32]) {
        const REED_SUPPORT_LOOSE_COVER: f32 = 0.06;
        for &vertex in vertices {
            if let Some(material) = self.values.get_mut(vertex as usize) {
                material.y = material.y.min(REED_SUPPORT_LOOSE_COVER);
            }
        }
    }
}

impl Terrain {
    pub(crate) fn has_ground_disturbance(&self) -> bool {
        !self.disturbed_ground.is_empty()
    }

    pub(crate) fn ground_disturbance_at(&self, point: Vec2) -> f32 {
        sample_vertex_field(self, point, |vertex| self.ground_disturbance(vertex)).clamp(0., 1.)
    }
}

fn sample_vertex_field<T>(terrain: &Terrain, point: Vec2, value: impl Fn(usize) -> T) -> T
where
    T: std::ops::Mul<f32, Output = T> + std::ops::Add<Output = T>,
{
    // A shoreline split can be smaller than the ordinary sampler's area
    // cutoff. A nearest vertex may then be on the other side of the bank.
    let sample = terrain.sample_triangle(point).or_else(|| {
        super::sampling::precise_triangle(terrain.mesh(), &terrain.triangle_index, point)
    });
    sample.map_or_else(
        || {
            let nearest = terrain.triangle_index.nearest_vertex(&terrain.mesh, point);
            value(nearest)
        },
        |(triangle, weights)| {
            value(triangle[0]) * weights[0]
                + value(triangle[1]) * weights[1]
                + value(triangle[2]) * weights[2]
        },
    )
}

// Bake the old terrain-scale slope and geology response into the source
// vertices. Detail noise is applied to these weights by the renderer.
fn surface_weights(material: Vec4, up: f32, height: f32) -> Vec4 {
    const UP_AT_37_DEGREES: f32 = 0.798_635_5;
    let m = material.clamp(Vec4::ZERO, Vec4::ONE);
    let slope = 1. - up.clamp(0., 1.);
    let steep = 1. - smoothstep(std::f32::consts::FRAC_1_SQRT_2, UP_AT_37_DEGREES, up);
    let geology_strength = (slope * (1.3 + 1.7 * m.x)).min(1.);
    let geology = smoothstep(0.3, 0.7, geology_strength) * smoothstep(0., 0.2, geology_strength);
    let forced_rock = smoothstep(0.91, 1., m.x);
    let exposed = (1. - m.y) * geology.max(forced_rock);

    let coastal_sand = if height <= 0. {
        m.w
    } else {
        m.w * m.y * (1. - smoothstep(2., 4., height))
    };
    let coastal_rock = smoothstep(0.08, 0.15, slope);
    let dirt = 1. - steep.max(exposed).max(coastal_sand * coastal_rock);
    let grass = if height > 0. && m.z < 1. {
        (0.59 + 0.41 * smoothstep(0., 0.35, m.y)) * dirt
    } else {
        0.
    };
    Vec4::new(
        dirt,
        grass,
        // Wetness follows the waterline even on steep rock.
        m.z,
        coastal_sand * (1. - coastal_rock) * (1. - steep),
    )
}

fn smoothstep(start: f32, end: f32, value: f32) -> f32 {
    let t = ((value - start) / (end - start)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// Additional terrain vertex signals exported independently from the four
/// established material channels: x = forest floor, y = settled stones.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct TerrainEnvironmentField {
    pub(super) values: Vec<Vec2>,
}

impl TerrainEnvironmentField {
    pub(super) fn from_masks(forest_floor: &[bool], stone_vertices: &[u32]) -> Self {
        let mut values = forest_floor
            .iter()
            .map(|&forest_floor| Vec2::new(f32::from(forest_floor), 0.0))
            .collect::<Vec<_>>();
        for &vertex in stone_vertices {
            if let Some(value) = values.get_mut(vertex as usize) {
                value.y = 1.0;
            }
        }
        Self { values }
    }

    pub(super) fn sample(&self, terrain: &Terrain, point: Vec2) -> Vec2 {
        sample_vertex_field(terrain, point, |vertex| {
            self.values[vertex] * (1. - terrain.ground_disturbance(vertex))
        })
    }
}

pub(crate) fn projected_vertex_control_areas(mesh: &Mesh) -> Vec<f32> {
    let mut areas = vec![0.0; mesh.vertices.len()];
    for triangle in mesh.triangles.chunks_exact(3) {
        let [a, b, c] = [
            mesh.vertices[triangle[0] as usize].truncate(),
            mesh.vertices[triangle[1] as usize].truncate(),
            mesh.vertices[triangle[2] as usize].truncate(),
        ];
        let share = (b - a).perp_dot(c - a).abs() / 6.0;
        for &vertex in triangle {
            areas[vertex as usize] += share;
        }
    }
    areas
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_river_bed_keeps_grass_out_even_on_a_slope() {
        let soil = Vec4::new(0.25, 1., 0., 0.);
        let meadow = surface_weights(soil, 0.75, 5.);
        let river_bed = surface_weights(Vec4::new(soil.x, soil.y, 1., soil.w), 0.75, 5.);
        assert!(meadow.y > 0.);
        assert_eq!(river_bed.y.to_bits(), 0.0_f32.to_bits());
        assert_eq!(river_bed.z.to_bits(), 1.0_f32.to_bits());
        assert_eq!(surface_weights(Vec4::Z, 0., 5.), Vec4::Z);
    }

    #[test]
    fn tile_cut_on_a_sloping_bank_is_wet_even_when_it_rounds_landward() {
        let rise = 1. / 4096.;
        let a = Vec3::new(0.25, 0.5, 0.01);
        let b = Vec3::new(1., 0.5 + rise, 0.01);
        let dry = Vec3::new(0.5, 0.5 - rise, 0.011);
        let terrain = Terrain::new(Mesh {
            vertices: vec![a, dry, b],
            triangles: vec![0, 1, 2],
            ..Mesh::default()
        });
        let field = TerrainMaterialField {
            values: vec![Vec4::Z, Vec4::Y, Vec4::Z],
        };
        let cut = crate::mesh::tile_cut(a, b, 0, 0.5).truncate();
        let weights = field.sample_surface_weights(&terrain, cut, true);
        assert_eq!(weights.z.to_bits(), 1.0_f32.to_bits());
        assert_eq!(weights.y.to_bits(), 0.0_f32.to_bits());
        let inland = cut.lerp(dry.truncate(), 0.5);
        let weights = field.sample_surface_weights(&terrain, inland, true);
        assert!((weights.z - 0.5).abs() < 0.001);
    }

    #[test]
    fn sub_metre_bank_keeps_full_bed_underwater_and_fades_only_on_land() {
        let step = 1. / 4096.;
        let bank = Vec3::new(0.5, 0.5, 0.01);
        let terrain = Terrain::new(Mesh {
            vertices: vec![
                bank,
                bank + Vec3::Y * step,
                bank - Vec3::X * step,
                bank + Vec3::X * step,
            ],
            triangles: vec![0, 1, 2, 0, 3, 1],
            ..Mesh::default()
        });
        let field = TerrainMaterialField {
            values: vec![Vec4::Z, Vec4::Z, Vec4::Z, Vec4::ZERO],
        };
        for offset in [-0.5, 0., 0.25, 0.5] {
            let point = bank.truncate() + Vec2::new(offset, 0.25) * step;
            let expected = 1. - offset.max(0.);
            for atlas in [false, true] {
                let weights = field.sample_surface_weights(&terrain, point, atlas);
                assert!((weights.z - expected).abs() < f32::EPSILON);
            }
        }
    }

    #[test]
    fn surface_weights_distinguish_worn_grass_dirt_stone_and_coastal_layers() {
        let meadow = Vec4::new(0.6, 0.8, 0., 0.);
        assert_eq!(surface_weights(meadow, 1., 12.), Vec4::new(1., 1., 0., 0.));

        let worn = surface_weights(Vec4::new(0.6, 0.08, 0., 0.), 1., 12.);
        assert!((worn.x - 1.).abs() < 1.0e-6);
        assert!((0.59..0.73).contains(&worn.y));
        assert_eq!(surface_weights(meadow, 0.6, 12.), Vec4::ZERO);
        assert_eq!(
            surface_weights(Vec4::new(1., 0., 0., 0.), 1., 12.),
            Vec4::ZERO
        );

        let coast = Vec4::new(0.4, 0.75, 0.5, 1.);
        assert_eq!(surface_weights(coast, 1., 1.), Vec4::new(1., 1., 0.5, 0.75));
        assert_eq!(surface_weights(coast, 1., -1.), Vec4::new(1., 0., 0.5, 1.));
        assert_eq!(surface_weights(coast, 0.6, 1.), Vec4::Z * 0.5);
    }

    #[test]
    fn render_weights_interpolate_the_source_vertices_for_reduced_lods() {
        let field = TerrainMaterialField {
            values: vec![Vec4::new(0.5, 0.5, 0., 0.); 3],
        };
        let mut terrain = Terrain::new(Mesh {
            vertices: vec![
                Vec3::new(0., 0., 0.01),
                Vec3::new(1., 0., 0.01),
                Vec3::new(0., 1., 0.01),
            ],
            normals: vec![Vec3::Z, Vec3::X, Vec3::X],
            triangles: vec![0, 1, 2],
            ..Mesh::default()
        });
        let point = Vec2::splat(0.25);
        assert_eq!(field.sample(&terrain, point), field.values[0]);
        assert_eq!(
            field.sample_surface_weights(&terrain, point, false),
            Vec4::new(0.5, 0.5, 0., 0.)
        );
        terrain.disturbed_ground = vec![1.; 3];
        assert_eq!(
            field.sample_surface_weights(&terrain, point, false),
            Vec4::new(1., 0.25, 0., 0.)
        );
        assert_eq!(
            field.sample_surface_weights(&terrain, point, true),
            Vec4::new(0.5, 0.25, 0., 0.)
        );
    }

    #[test]
    fn initial_soil_blanket_covers_only_land_in_world_metres() {
        let mesh = Mesh {
            vertices: vec![
                Vec3::new(0.0, 0.0, -0.1),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.001),
                Vec3::new(1.0, 1.0, 0.1),
            ],
            ..Mesh::default()
        };
        let mut material = SurfaceMaterial::empty(mesh.vertices.len());
        material.initialize_soil(&mesh, 2.0);
        assert_eq!(material.depths()[0].to_bits(), 0.0_f32.to_bits());
        assert_eq!(material.depths()[1].to_bits(), 0.0_f32.to_bits());
        for &depth in &material.depths()[2..] {
            assert!((depth * super::super::ISLAND_WORLD_METRES - 2.0).abs() < 1.0e-6);
        }
        material.initialize_soil(&mesh, 0.0);
        assert_eq!(material, SurfaceMaterial::empty(mesh.vertices.len()));
    }

    #[test]
    fn tessellated_material_transfer_preserves_mesh_topology() {
        let source = Mesh {
            vertices: vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(2.0, 0.0, 0.0),
                Vec3::new(2.0, 1.0, 8.0),
                Vec3::new(0.0, 1.0, 0.0),
            ],
            triangles: vec![0, 1, 2, 0, 2, 3],
            ..Mesh::default()
        };
        let expected_triangles = source.triangles.clone();
        let mut flippable = source.clone();
        assert_eq!(flippable.optimize_surface_triangulation(), 1);

        let material = SurfaceMaterial {
            deposited_depth: vec![0.01; source.vertices.len()],
            bedrock_hardness: vec![0.5; source.vertices.len()],
            sea_proximity: vec![0.0; source.vertices.len()],
            submerged_river_carve: None,
            coastal_strip: None,
        };
        let tessellation = TessellationResult {
            mesh: source.clone(),
            new_vertices: Vec::new(),
        };

        let (mesh, _) = material.into_tessellated(&source, tessellation);

        assert_eq!(mesh.triangles, expected_triangles);
    }

    #[test]
    fn tessellation_stencils_extend_cached_coastal_signals() {
        let source = Mesh::delaunay(&[Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y]);
        let mut material = SurfaceMaterial::empty(source.vertices.len());
        material.set_sea_proximity(vec![1.0, 0.75, 0.25, 0.0]);
        material.submerged_river_carve = Some(vec![1.0, 1.0, 0.0, 0.0]);
        let tessellation = source.tessellated_attributed();
        let expected: Vec<(usize, f32, f32)> = tessellation
            .new_vertices
            .iter()
            .map(|stencil| {
                let count = usize::from(stencil.count);
                let strength = stencil.surrounding[..count]
                    .iter()
                    .map(|&vertex| material.sea_proximity[vertex as usize])
                    .sum::<f32>()
                    / count as f32;
                let submerged_carve = stencil.surrounding[..count]
                    .iter()
                    .map(|&vertex| {
                        material.submerged_river_carve.as_ref().unwrap()[vertex as usize]
                    })
                    .sum::<f32>()
                    / count as f32;
                (stencil.vertex as usize, strength, submerged_carve)
            })
            .collect();

        let (_, material) = material.into_tessellated(&source, tessellation);

        for (vertex, expected_sea_proximity, expected_submerged_carve) in expected {
            assert!((material.sea_proximity[vertex] - expected_sea_proximity).abs() < 1.0e-6);
            assert!(
                (material.submerged_river_carve.as_ref().unwrap()[vertex]
                    - expected_submerged_carve)
                    .abs()
                    < 1.0e-6
            );
        }
    }

    #[test]
    fn river_bed_and_forced_rock_use_independent_channels() {
        let material = SurfaceMaterial {
            deposited_depth: vec![0.0, 0.002, 0.001],
            bedrock_hardness: vec![0.25, 0.5, 0.75],
            sea_proximity: vec![1.0, 0.5, 0.0],
            submerged_river_carve: None,
            coastal_strip: None,
        };

        let field = TerrainMaterialField::from_surface(
            &material,
            &[true, false, false],
            &[false, true, false],
        );

        assert_eq!(field.values[0], Vec4::new(0.25, 0.0, 1.0, 1.0));
        assert_eq!(field.values[1], Vec4::new(1.0, 0.0, 0.0, 0.5));
        assert_eq!(field.values[2], Vec4::new(0.75, 0.5, 0.0, 0.0));
    }

    #[test]
    fn environment_records_forest_floor_and_stones_independently() {
        let field = TerrainEnvironmentField::from_masks(&[false, true, false], &[0, 1]);

        assert_eq!(field.values[0], Vec2::Y);
        assert_eq!(field.values[1], Vec2::ONE);
        assert_eq!(field.values[2], Vec2::ZERO);
    }

    #[test]
    fn reed_support_only_caps_the_selected_loose_cover_channel() {
        let original = Vec4::new(0.4, 0.9, 0.7, 0.3);
        let mut field = TerrainMaterialField {
            values: vec![original, original],
        };
        field.suppress_grass_at_vertices(&[1]);
        assert_eq!(field.values[0], original);
        assert_eq!(field.values[1], Vec4::new(0.4, 0.06, 0.7, 0.3));
    }
}
