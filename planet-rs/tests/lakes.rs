use planet_rs::{DVec3, ImpactOptions, PlanetMesh, PlanetOptions, PlanetTerrain, TerrainOptions};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};
use std::iter::successors;

const SEED: u64 = 115;
const RIM_ANGLE: f64 = 0.45;
const DEEP_FLOOR_ANGLE: f64 = 0.22;

fn bowl_height(direction: DVec3) -> f64 {
    let angle = direction.y.acos();
    let east = (direction.x / angle.sin().max(f64::MIN_POSITIVE)).max(0.0);
    let rim = 0.125 - 0.080 * east.powi(4);
    match angle {
        x if x < 0.30 => 0.012 + x * 0.040,
        x if x < RIM_ANGLE => 0.024 + (rim - 0.024) * (x - 0.30) / (RIM_ANGLE - 0.30),
        x if x < 0.56 => rim + 0.008 * (x - RIM_ANGLE),
        x if x < 0.94 => rim - (rim + 0.025) * (x - 0.56) / 0.38,
        _ => -0.025,
    }
}

// Find the lowest possible maximum terrain height on any route from the
// bowl's centre to the ocean. This uses the original input mesh, before the
// formation stages or final river grading can modify the sill.
fn lowest_spill(mesh: &PlanetMesh, heights: &[f64]) -> f64 {
    let start = mesh
        .directions
        .iter()
        .enumerate()
        .max_by(|(_, a), (_, b)| a.y.total_cmp(&b.y))
        .unwrap()
        .0;
    let mut neighbours = vec![Vec::new(); heights.len()];
    for face in &mesh.triangles {
        let [a, b, c] = face.map(|i| i as usize);
        for (from, to) in [(a, b), (b, c), (c, a)] {
            neighbours[from].push(to);
            neighbours[to].push(from);
        }
    }
    let mut levels = vec![f64::INFINITY; heights.len()];
    levels[start] = heights[start];
    // All path levels start at a positive elevation, so their float bits
    // are ordered numerically in the heap.
    let mut queue = BinaryHeap::from([Reverse((levels[start].to_bits(), start))]);
    while let Some(Reverse((level, from))) = queue.pop() {
        let level = f64::from_bits(level);
        if level > levels[from] {
            continue;
        }
        if heights[from] < 0.0 {
            return level;
        }
        for &to in &neighbours[from] {
            let next = level.max(heights[to]);
            if next < levels[to] {
                levels[to] = next;
                queue.push(Reverse((next.to_bits(), to)));
            }
        }
    }
    panic!("authored bowl must have a route to its surrounding ocean")
}

fn assert_standing_surface(terrain: &PlanetTerrain, level: f64, outlet: DVec3) {
    let surface = &terrain.river_surface;
    let mut floor_faces = 0;
    let mut outlet_edges = BTreeMap::<[u32; 2], (usize, usize)>::new();
    let floor_boundary = DEEP_FLOOR_ANGLE.cos();
    for (&[a, b, c], &standing) in surface.triangles.iter().zip(&surface.standing_faces) {
        let positions = [a, b, c].map(|i| surface.positions[i as usize]);
        if positions.iter().all(|p| p.normalize().y > floor_boundary) {
            assert!(standing, "the interior of the bowl has standing water");
            assert!(
                positions
                    .iter()
                    .all(|p| (p.length() - 1.0 - level).abs() < 1.0e-9),
                "the standing surface must follow a constant radius"
            );
            floor_faces += 1;
        }
        for (a, b) in [(a, b), (b, c), (c, a)] {
            let edge = [a.min(b), a.max(b)];
            let middle = surface.positions[a as usize] + surface.positions[b as usize];
            if middle.normalize().distance_squared(outlet) < 0.15_f64.powi(2) {
                let (wet, flowing) = outlet_edges.entry(edge).or_default();
                *wet += usize::from(standing);
                *flowing += usize::from(!standing);
            }
        }
    }
    assert_eq!(surface.triangles.len(), surface.standing_faces.len());
    assert!(
        floor_faces >= 6,
        "standing water must cover the basin floor"
    );
    assert!(
        outlet_edges.values().any(|&faces| faces == (1, 1)),
        "the standing and flowing triangles must share a mesh edge at the outlet"
    );
}

#[test]
fn authored_bowl_preserves_its_floor_and_spills_into_a_connected_river() {
    let mesh = planet_rs::generate(PlanetOptions {
        seed: SEED,
        vertex_count: 1_536,
        ..PlanetOptions::default()
    })
    .unwrap();
    let heights: Vec<_> = mesh.directions.iter().copied().map(bowl_height).collect();
    let spill = lowest_spill(&mesh, &heights);
    let settings = TerrainOptions {
        river_catchment: 0.010,
        hydraulic_passes: 0,
        thermal_passes: 0,
        refinement_passes: 0,
        smoothing_passes: 0,
        river_refinement_passes: 2,
        impacts: ImpactOptions {
            enabled: false,
            ..ImpactOptions::default()
        },
        ..TerrainOptions::default()
    };
    let terrain = PlanetTerrain::from_elevations(mesh, heights, SEED, settings).unwrap();
    let lake = terrain
        .lakes
        .iter()
        .min_by(|a, b| (a.level - spill).abs().total_cmp(&(b.level - spill).abs()))
        .expect("a wide basin with a selected spill route must form a lake");
    // Formation makes one channel incision before the final lake is detected.
    assert!((spill - settings.river_depth..=spill + 1.0e-9).contains(&lake.level));
    assert!((terrain.water_elevations[lake.outlet] - lake.level).abs() < 1.0e-9);
    assert!(terrain.rivers.iter().any(|river| river.from == lake.outlet));
    let receivers = &terrain.drainage.receivers;
    let mouth = successors(Some(lake.outlet), |&i| receivers[i])
        .take(receivers.len())
        .last()
        .unwrap();
    assert!(
        receivers[mouth].is_none() && terrain.elevations[mouth] < 0.0,
        "the final outlet route must reach the ocean"
    );

    let mut floor_vertices = 0;
    let floor_boundary = DEEP_FLOOR_ANGLE.cos();
    for (i, &direction) in terrain.topology.directions.iter().enumerate() {
        if direction.y > floor_boundary {
            assert!(terrain.elevations[i] < lake.level - 0.005);
            assert!((terrain.elevations[i] - bowl_height(direction)).abs() < 0.005);
            assert!((terrain.water_elevations[i] - lake.level).abs() < 1.0e-9);
            floor_vertices += 1;
        }
    }
    assert!(
        floor_vertices >= 6,
        "the bowl must contain sampled floor vertices"
    );
    assert_standing_surface(
        &terrain,
        lake.level,
        terrain.topology.directions[lake.outlet],
    );
    terrain.validate().unwrap();
}
