use super::{Adjacency, FinishedBanks, ISLAND_WORLD_METRES, Lakes, Mesh, follow_finished_banks};

const MINIMUM_DEPTH: f32 = 0.5 / ISLAND_WORLD_METRES;

pub(super) fn connected_ocean(
    terrain: &Mesh,
    adjacency: &Adjacency,
    perimeter: &[bool],
    coastal_strip: bool,
) -> Vec<bool> {
    let mut ocean = vec![false; terrain.vertices.len()];
    let mut pending = Vec::new();
    for (vertex, (&point, &edge)) in terrain.vertices.iter().zip(perimeter).enumerate() {
        if !edge || point.z >= 0.0 {
            continue;
        }
        // A coastal side seam can continue an inland depression. A closed
        // island opens to sea at the geographic boundary on all four sides.
        let open_edge = point.y <= 0.0
            || (!coastal_strip && (point.x <= 0.0 || point.x >= 1.0 || point.y >= 1.0));
        if open_edge {
            ocean[vertex] = true;
            pending.push(vertex);
        }
    }
    flood_ocean(terrain, adjacency, &mut ocean, pending);
    ocean
}

pub(super) fn extend_ocean(
    terrain: &Mesh,
    adjacency: &Adjacency,
    estuaries: &[bool],
    ocean: &mut [bool],
) {
    let mut pending = Vec::new();
    for (vertex, (&estuary, sea)) in estuaries.iter().zip(&mut *ocean).enumerate() {
        if estuary && !*sea {
            *sea = true;
            pending.push(vertex);
        }
    }
    flood_ocean(terrain, adjacency, ocean, pending);
}

fn flood_ocean(terrain: &Mesh, adjacency: &Adjacency, ocean: &mut [bool], mut pending: Vec<usize>) {
    while let Some(vertex) = pending.pop() {
        for &next in &adjacency[vertex] {
            if !ocean[next] && terrain.vertices[next].z <= 0.0 {
                ocean[next] = true;
                pending.push(next);
            }
        }
    }
}

pub(super) fn take_open_basins(
    lakes: &mut Lakes,
    banks: &FinishedBanks<'_>,
    ocean: &[bool],
    original_members: &[(usize, usize)],
    protected: &[bool],
) -> Vec<bool> {
    let mut estuaries = Vec::new();
    let mut opened = vec![false; lakes.lakes.len()];
    let mut pending = Vec::new();
    for vertex in 0..lakes.vertex_lake.len() {
        let Some(basin) = lakes.vertex_lake[vertex] else {
            continue;
        };
        let level = lakes.lakes[basin].level;
        if !banks.adjacency[vertex]
            .iter()
            .any(|&next| ocean[next] && banks.permits_lake(next, basin, level))
        {
            continue;
        }

        estuaries.resize(ocean.len(), false);
        opened[basin] = true;
        lakes.vertex_lake[vertex] = None;
        estuaries[vertex] = true;
        pending.push(vertex);
        // Flood only through members of this connected wet component. The
        // open sea must not carry a lake through to an unrelated low basin.
        while let Some(member) = pending.pop() {
            for &next in &banks.adjacency[member] {
                if lakes.vertex_lake[next] == Some(basin) {
                    lakes.vertex_lake[next] = None;
                    estuaries[next] = true;
                    pending.push(next);
                }
            }
        }
    }
    if estuaries.is_empty() {
        return estuaries;
    }

    // River shaping can lift the old lake bed out of the finished wet mask.
    // Retain its original footprint, even where that happens to the inlet.
    for &(vertex, basin) in original_members {
        if opened[basin] && !protected[vertex] {
            estuaries[vertex] = true;
        }
    }
    for (vertex, member) in lakes.vertex_lake.iter_mut().enumerate() {
        if member.is_some_and(|basin| opened[basin]) {
            estuaries[vertex] |= !protected[vertex];
            *member = None;
        }
    }
    // Recover the former water extent before the cutoff against the sea.
    // A lake that spread into the ocean could also extend across shallow
    // ground on the far side of its original inlet.
    let mut old_membership = vec![None; estuaries.len()];
    for &(vertex, basin) in original_members {
        old_membership[vertex] = Some(basin);
    }
    follow_finished_banks(&mut old_membership, &lakes.lakes, banks, &[], &[]);
    for (vertex, old_basin) in old_membership.into_iter().enumerate() {
        if old_basin.is_some_and(|basin| opened[basin]) && !protected[vertex] {
            estuaries[vertex] = true;
        }
    }
    // Water occupied the clipped interior of every incident face. Lower its
    // high corners as well so interpolated terrain cannot breach sea level.
    let mut footprint = estuaries.clone();
    for face in banks.terrain.triangles.chunks_exact(3) {
        if face.iter().any(|&vertex| estuaries[vertex as usize]) {
            for &vertex in face {
                let vertex = vertex as usize;
                footprint[vertex] |= !protected[vertex];
            }
        }
    }
    footprint
}

pub(super) fn lower_bed(terrain: &mut Mesh, estuaries: &[bool]) -> bool {
    let mut lowered = false;
    for (point, &estuary) in terrain.vertices.iter_mut().zip(estuaries) {
        if estuary && point.z > -MINIMUM_DEPTH {
            point.z = -MINIMUM_DEPTH;
            lowered = true;
        }
    }
    lowered
}

#[cfg(test)]
mod tests {
    use super::super::{Lake, LakeChannels, LakeWater, River, Vec2, Vec3};
    use super::*;
    use crate::rivers::RiverNode;

    const WIDTH: usize = 9;
    const METRE: f32 = 1.0 / ISLAND_WORLD_METRES;

    fn vertex(x: usize, y: usize) -> usize {
        y * WIDTH + x
    }

    fn mesh() -> Mesh {
        let mut terrain = Mesh::default();
        for y in 0..7 {
            for x in 0..WIDTH {
                let height = if y == 0 { -6.0 } else { 4.0 };
                terrain
                    .vertices
                    .push(Vec3::new(x as f32 * 2.0, y as f32 * 2.0, height) * METRE);
                if x > 0 && y > 0 {
                    let a = vertex(x - 1, y - 1);
                    let b = vertex(x, y - 1);
                    let c = vertex(x - 1, y);
                    let d = vertex(x, y);
                    terrain
                        .triangles
                        .extend([a, b, d, a, d, c].map(|index| index as u32));
                }
            }
        }
        terrain
    }

    #[test]
    fn an_open_basin_becomes_ocean_without_draining_other_wet_components() {
        let mut terrain = mesh();
        let deep_water = vertex(2, 1);
        let mouth = vertex(2, 2);
        let sea_link = vertex(3, 1);
        let far_edge = vertex(4, 1);
        let far_shore = vertex(4, 2);
        let basin = vertex(2, 3);
        let protected_shore = vertex(1, 3);
        let raised_bank = vertex(2, 4);
        let isolated_same_lake = vertex(6, 4);
        let other_lake = vertex(6, 2);
        for (vertex, height) in [
            (deep_water, -2.0),
            (sea_link, -2.0),
            (far_edge, -2.0),
            (far_shore, 0.15),
            (mouth, 0.1),
            (basin, 0.2),
            (protected_shore, 0.25),
            (isolated_same_lake, 0.1),
            (other_lake, 0.4),
        ] {
            terrain.vertices[vertex].z = height * METRE;
        }
        let mut membership = vec![None; terrain.vertices.len()];
        membership[basin] = Some(0);
        membership[raised_bank] = Some(0);
        membership[isolated_same_lake] = Some(2);
        membership[other_lake] = Some(1);
        let mut water = LakeWater::new(
            Lakes {
                vertex_lake: membership,
                lakes: [0.3, 0.8, 0.3]
                    .map(|height| Lake {
                        outlet: 0,
                        level: height * METRE,
                        route: Vec::new(),
                    })
                    .into(),
            },
            LakeChannels {
                visible: vec![1; terrain.vertices.len()],
                heights: vec![0.2 * METRE; terrain.vertices.len()],
                uv: vec![Vec2::ZERO; terrain.vertices.len()],
                owners: Vec::new(),
            },
        );
        let mut protected = terrain.perimeter_mask();
        protected[protected_shore] = true;
        let mut original = terrain.clone();
        let estuaries = water.finish_banks(&mut terrain, &[], true, &protected);
        assert!(estuaries[mouth] && estuaries[basin] && estuaries[raised_bank]);
        assert!(terrain.vertices[raised_bank].z < 0.0);
        assert!(estuaries[far_shore] && terrain.vertices[far_shore].z < 0.0);
        assert!(!estuaries[protected_shore] && !estuaries[isolated_same_lake]);
        assert!(LakeWater::lower_estuary_bed(&mut original, &estuaries));
        assert_eq!(terrain.vertices, original.vertices);
        assert!(!LakeWater::lower_estuary_bed(&mut terrain, &estuaries));
        let ocean = LakeWater::open_ocean(&terrain, &terrain.adjacency(), true);
        assert!(ocean[mouth] && ocean[basin]);
        assert_eq!(
            terrain.vertices[deep_water].z.to_bits(),
            (-2.0 * METRE).to_bits()
        );
        assert_eq!(
            terrain.vertices[protected_shore].z.to_bits(),
            (0.25 * METRE).to_bits()
        );
        assert_eq!(water.channels.heights[basin].to_bits(), 0.0_f32.to_bits());
        assert_eq!(water.lakes.vertex_lake[isolated_same_lake], Some(2));
        assert_eq!(water.lakes.vertex_lake[other_lake], Some(1));
        let mut river_bed = vec![false; terrain.vertices.len()];
        let mut water_bed = crate::rivers::WaterBed::new(terrain.vertices.len());
        let (_, standing, _) = water.build(&terrain, &[], &mut river_bed, &mut water_bed);
        assert!(!standing.triangles.is_empty());
        assert!(
            standing
                .vertices
                .contains(&terrain.vertices[isolated_same_lake].with_z(0.3 * METRE))
        );
        assert!(
            standing
                .vertices
                .contains(&terrain.vertices[other_lake].with_z(0.8 * METRE))
        );
        assert!(
            !standing
                .vertices
                .contains(&terrain.vertices[basin].with_z(0.8 * METRE))
        );
    }

    #[test]
    fn submerged_side_and_inland_pockets_need_a_path_to_the_sea_edge() {
        let mut terrain = mesh();
        let side = vertex(0, 4);
        let adjacent = vertex(1, 4);
        let inland = vertex(5, 4);
        for vertex in [side, adjacent, inland] {
            terrain.vertices[vertex].z = -METRE;
        }
        let ocean = LakeWater::open_ocean(&terrain, &terrain.adjacency(), true);
        assert!(ocean[vertex(0, 0)]);
        assert!(!ocean[side] && !ocean[adjacent] && !ocean[inland]);
    }

    #[test]
    fn an_ordinary_island_can_open_an_estuary_at_its_west_edge() {
        let mut terrain = mesh();
        for point in &mut terrain.vertices[..WIDTH] {
            point.z = 4.0 * METRE;
        }
        let edge = vertex(0, 4);
        let mouth = vertex(1, 4);
        let basin = vertex(2, 4);
        let hole = vertex(6, 4);
        terrain.vertices[edge].z = -2.0 * METRE;
        terrain.vertices[mouth].z = 0.2 * METRE;
        terrain.vertices[basin].z = 0.1 * METRE;
        terrain.vertices[hole].z = -METRE;
        let offset = 3 * terrain
            .triangles
            .chunks_exact(3)
            .position(|face| face.contains(&(hole as u32)))
            .unwrap();
        terrain.triangles.drain(offset..offset + 3);
        let protected = terrain.perimeter_mask();
        assert!(protected[edge] && protected[hole]);

        let mut water = single_lake(&terrain, basin, mouth, 0.6 * METRE);
        let estuaries = water.finish_banks(&mut terrain, &[], false, &protected);
        assert!(estuaries[mouth] && estuaries[basin] && !estuaries[edge]);
        assert_eq!(water.lakes.vertex_lake[basin], None);
        assert_eq!(terrain.vertices[edge].z.to_bits(), (-2.0 * METRE).to_bits());
        let ocean = LakeWater::open_ocean(&terrain, &terrain.adjacency(), false);
        assert!(ocean[edge] && ocean[mouth] && ocean[basin]);
        assert!(!ocean[hole]);
    }

    fn single_lake(terrain: &Mesh, basin: usize, outlet: usize, level: f32) -> LakeWater {
        let mut membership = vec![None; terrain.vertices.len()];
        membership[basin] = Some(0);
        LakeWater::new(
            Lakes {
                vertex_lake: membership,
                lakes: vec![Lake {
                    outlet,
                    level,
                    route: Vec::new(),
                }],
            },
            LakeChannels {
                visible: Vec::new(),
                heights: Vec::new(),
                uv: Vec::new(),
                owners: Vec::new(),
            },
        )
    }

    #[test]
    fn a_lake_keeps_its_level_upstream_of_a_sea_going_spill() {
        let mut terrain = mesh();
        let sea = vertex(2, 1);
        let outlet = vertex(2, 2);
        let basin = vertex(2, 3);
        let level = 0.6 * METRE;
        terrain.vertices[sea].z = -METRE;
        terrain.vertices[outlet].z = 0.2 * METRE;
        terrain.vertices[basin].z = 0.1 * METRE;
        let spill = River {
            nodes: [outlet, sea]
                .map(|vertex| RiverNode {
                    vertex,
                    flow: 1,
                    surface: level,
                    position: terrain.vertices[vertex],
                })
                .into(),
            join: None,
        };
        let mut water = single_lake(&terrain, basin, outlet, level);
        water.lakes.lakes[0].route = vec![outlet, sea];
        let protected = terrain.perimeter_mask();
        let estuaries = water.finish_banks(&mut terrain, &[spill], true, &protected);
        assert!(estuaries.is_empty());
        assert_eq!(water.lakes.vertex_lake[basin], Some(0));
        assert_eq!(water.lakes.vertex_lake[outlet], Some(0));
        assert_eq!(water.lakes.vertex_lake[sea], None);
        let contact = super::super::shore_intersection(&terrain, sea, outlet, 0.0).extend(level);
        let (_, standing, _) = water.build(
            &terrain,
            &[],
            &mut vec![false; terrain.vertices.len()],
            &mut crate::rivers::WaterBed::new(terrain.vertices.len()),
        );
        assert!(standing.vertices.contains(&contact));
        assert!(
            !standing
                .vertices
                .contains(&terrain.vertices[sea].with_z(level))
        );
    }
}
