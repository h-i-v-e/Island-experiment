//! Connect accepted lake basins to sea without changing terrain elevations.

use super::drainage::Drainage;
use super::lakes::{Lake, Lakes};
use super::{Adjacency, Mesh};

pub(super) fn connect(
    terrain: &Mesh,
    adjacency: &Adjacency,
    original: &Drainage,
    ocean: &[bool],
    lakes: &Lakes,
) -> Option<Drainage> {
    // Stage all changes on one owned receiver map so failed routing can leave
    // the original drainage and its already-resolved channel contacts intact.
    let mut downstream = original.downstream.clone();
    route_lake_interiors(adjacency, lakes, &mut downstream)?;

    let mut committed = vec![false; downstream.len()];
    let mut alternate_outlets = Vec::new();
    let mut tail = Vec::new();
    for (index, lake) in lakes.lakes.iter().enumerate() {
        if original.reaches_ocean[lake.outlet]
            && retain_dry_tail(terrain, original, ocean, lakes, lake, &mut tail)
        {
            for &vertex in &tail {
                committed[vertex] = true;
            }
        } else {
            alternate_outlets.push(index);
        }
    }
    for index in alternate_outlets {
        route_alternate_outlet(
            adjacency,
            ocean,
            lakes,
            index,
            &mut downstream,
            &mut committed,
        )?;
    }

    let reaches_ocean = sea_reachability(&downstream, ocean)?;
    for lake in &lakes.lakes {
        if !reaches_ocean[lake.outlet] || !tail_fits_spill(terrain, &downstream, ocean, lakes, lake)
        {
            return None;
        }
    }
    Some(Drainage {
        downstream,
        reaches_ocean,
    })
}

fn route_lake_interiors(
    adjacency: &Adjacency,
    lakes: &Lakes,
    downstream: &mut [usize],
) -> Option<()> {
    const UNROUTED: usize = usize::MAX;

    let mut remaining = 0;
    for (next, lake) in downstream.iter_mut().zip(&lakes.vertex_lake) {
        if lake.is_some() {
            *next = UNROUTED;
            remaining += 1;
        }
    }

    let mut vertices = Vec::new();
    for (index, lake) in lakes.lakes.iter().enumerate() {
        if lakes.vertex_lake[lake.outlet].is_some() {
            return None;
        }
        vertices.clear();
        vertices.push(lake.outlet);
        let mut cursor = 0;
        while let Some(&toward_outlet) = vertices.get(cursor) {
            cursor += 1;
            for &vertex in &adjacency[toward_outlet] {
                if lakes.vertex_lake[vertex] == Some(index) && downstream[vertex] == UNROUTED {
                    downstream[vertex] = toward_outlet;
                    vertices.push(vertex);
                    remaining -= 1;
                }
            }
        }
        if vertices.len() == 1 {
            return None;
        }
    }
    (remaining == 0).then_some(())
}

fn retain_dry_tail(
    terrain: &Mesh,
    original: &Drainage,
    ocean: &[bool],
    lakes: &Lakes,
    lake: &Lake,
    tail: &mut Vec<usize>,
) -> bool {
    tail.clear();
    let mut vertex = lake.outlet;
    for _ in 0..original.downstream.len() {
        if lakes.vertex_lake[vertex].is_some() || terrain.vertices[vertex].z > lake.level {
            break;
        }
        tail.push(vertex);
        if ocean[vertex] {
            return true;
        }
        let next = original.downstream[vertex];
        if next == vertex {
            break;
        }
        vertex = next;
    }
    false
}

fn route_alternate_outlet(
    adjacency: &Adjacency,
    ocean: &[bool],
    lakes: &Lakes,
    index: usize,
    downstream: &mut [usize],
    committed: &mut [bool],
) -> Option<()> {
    let lake = &lakes.lakes[index];
    let (&first, rest) = lake.route.split_first()?;
    if first != lake.outlet {
        return None;
    }

    let mut vertex = first;
    for &next in rest {
        if ocean[vertex] || committed[vertex] || lakes.vertex_lake[vertex].is_some() {
            break;
        }
        if !adjacency[vertex].contains(&next) {
            return None;
        }
        downstream[vertex] = next;
        committed[vertex] = true;
        vertex = next;
    }
    match lakes.vertex_lake[vertex] {
        Some(receiver) => (receiver != index).then_some(()),
        None => (ocean[vertex] || committed[vertex]).then_some(()),
    }
}

fn tail_fits_spill(
    terrain: &Mesh,
    downstream: &[usize],
    ocean: &[bool],
    lakes: &Lakes,
    lake: &Lake,
) -> bool {
    // This chain has already been checked for cycles and ocean connectivity.
    let mut vertex = lake.outlet;
    while !ocean[vertex] {
        let height = lakes.vertex_lake[vertex]
            .map_or(terrain.vertices[vertex].z, |index| lakes.lakes[index].level);
        if height > lake.level {
            return false;
        }
        vertex = downstream[vertex];
    }
    true
}

#[derive(Clone, Copy)]
enum Visit {
    Unvisited,
    InPath,
    Resolved,
}

fn sea_reachability(downstream: &[usize], ocean: &[bool]) -> Option<Vec<bool>> {
    let mut visited = vec![Visit::Unvisited; downstream.len()];
    let mut reaches_ocean = vec![false; downstream.len()];
    let mut path = Vec::new();
    for start in 0..downstream.len() {
        if matches!(visited[start], Visit::Resolved) {
            continue;
        }
        let mut vertex = start;
        let reaches_sea = loop {
            match visited[vertex] {
                Visit::Resolved => break reaches_ocean[vertex],
                Visit::InPath => return None,
                Visit::Unvisited => {}
            }
            let next = downstream[vertex];
            if next == vertex {
                break ocean[vertex];
            }
            visited[vertex] = Visit::InPath;
            path.push(vertex);
            vertex = next;
        };
        visited[vertex] = Visit::Resolved;
        reaches_ocean[vertex] = reaches_sea;
        for vertex in path.drain(..) {
            visited[vertex] = Visit::Resolved;
            reaches_ocean[vertex] = reaches_sea;
        }
    }
    Some(reaches_ocean)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Vec3;
    use crate::rivers::tracing::calculate_flow_and_catchment;

    fn basin() -> (Mesh, Adjacency, [bool; 10], Lakes) {
        let heights = [0.0, 2.0, 4.0, 1.0, 2.0, 6.0, 3.0, 5.0, 6.0, 10.0];
        let mut terrain = Mesh::default();
        terrain.vertices.extend(
            heights
                .into_iter()
                .enumerate()
                .map(|(index, height)| Vec3::new(index as f32, 0.0, height)),
        );
        terrain.vertices[9].y = 1.0;
        for [left, right] in [
            [0, 1],
            [1, 2],
            [2, 3],
            [3, 4],
            [4, 5],
            [2, 6],
            [6, 0],
            [2, 7],
            [7, 0],
            [5, 7],
            [4, 8],
        ] {
            terrain.triangles.extend([left, right, 9]);
        }
        let adjacency = terrain.adjacency();
        let ocean = [
            true, false, false, false, false, false, false, false, false, false,
        ];
        let mut vertex_lake = vec![None; 10];
        vertex_lake[3] = Some(0);
        vertex_lake[4] = Some(0);
        let lakes = Lakes {
            vertex_lake,
            lakes: vec![Lake {
                outlet: 2,
                level: 4.0,
                route: vec![2, 6, 0],
            }],
        };
        (terrain, adjacency, ocean, lakes)
    }

    fn original(outlet_receiver: usize) -> Drainage {
        Drainage {
            downstream: vec![0, 0, outlet_receiver, 4, 5, 7, 0, 0, 4, 9],
            reaches_ocean: vec![true, true, true, true, true, true, true, true, true, false],
        }
    }

    #[test]
    fn wet_interior_contributes_its_flow_to_preserved_dry_suffix() {
        let (terrain, adjacency, ocean, lakes) = basin();
        let original = original(1);
        let connected = connect(&terrain, &adjacency, &original, &ocean, &lakes).unwrap();

        assert_eq!(connected.downstream, [0, 0, 1, 2, 3, 7, 0, 0, 4, 9]);
        assert_eq!(connected.reaches_ocean, original.reaches_ocean);
        let (flow, _) = calculate_flow_and_catchment(&terrain, &connected.downstream);
        assert_eq!(flow[2], 4);
        assert_eq!(flow[0], 9);
    }

    #[test]
    fn higher_old_tail_uses_certified_alternate_spill_route() {
        let (terrain, adjacency, ocean, lakes) = basin();
        let original = original(7);
        let connected = connect(&terrain, &adjacency, &original, &ocean, &lakes).unwrap();

        assert_eq!(connected.downstream, [0, 0, 6, 2, 3, 7, 0, 0, 4, 9]);
        assert_eq!(original.downstream[2], 7);
    }

    #[test]
    fn cyclic_routes_are_rejected() {
        assert!(sea_reachability(&[0, 2, 1], &[true, false, false]).is_none());
    }
}
