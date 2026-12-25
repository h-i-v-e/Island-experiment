use super::*;
use crate::piers::{build_pier_meshes, find_coastal_pier};
use std::collections::HashMap;

const BOUNDS: [Vec2; 2] = [Vec2::new(-125., -240.), Vec2::new(125., 65.)];
const SEA: f32 = 0.;

fn coast(point: Vec2) -> Option<f32> {
    Some(if point.y < 0. {
        (point.y * 0.095).max(-14.)
    } else {
        point.y * 0.15
    })
}

fn harbour() -> HarbourPlan {
    find_coastal_harbour(0., SEA, BOUNDS, &coast, &|_| true, Some)
        .expect("shallow shelving beach fits the harbour")
}

#[test]
fn reuses_the_landfall_with_a_shorter_straight_explorer_berth() {
    let plan = harbour();
    assert_eq!(plan, harbour());
    let layout = plan.layout;
    let old = find_coastal_pier(0., SEA, BOUNDS, &coast, &|_| true, Some).unwrap();
    assert!(old.shore.distance(layout.shore) < 0.02);
    assert!(layout.shore.distance(layout.end) + 30. < old.shore.distance(old.end));
    assert_eq!(layout.axis, Vec2::NEG_Y);
    assert_eq!(layout.berth.heading, -layout.axis);
    assert!(
        (layout.berth.approach - layout.berth.position)
            .truncate()
            .normalize()
            .dot(layout.axis)
            > 0.999
    );
    for y in stations(plan.mouth - 12., plan.mouth + 14., 1.) {
        for x in [-CHANNEL_HALF_WIDTH, 0., CHANNEL_HALF_WIDTH] {
            assert!(plan.depth(x, y) >= MIN_DEPTH);
            assert!(plan.clear_of_walls(Vec2::new(x, y)));
        }
    }
    let dredged = |point| Some(plan.bed_height(point, coast(point)?));
    let meshes = build_pier_meshes(&layout, &dredged).unwrap();
    let berth = plan.frame.local(layout.berth.position.truncate()).y;
    let deck_end = plan.frame.local(layout.end).y;
    assert!((deck_end - berth - 19.).abs() < 0.01);
    let [bow_fitting, stern_fitting] = meshes
        .metal
        .vertices
        .iter()
        .map(|point| plan.frame.local(point.truncate()).y)
        .fold(
            [f32::INFINITY, f32::NEG_INFINITY],
            |[first, last], station| [first.min(station), last.max(station)],
        );
    assert!(bow_fitting < berth - 17.);
    assert!((berth + 17. ..deck_end).contains(&stern_fitting));
    assert!(
        meshes
            .navigation
            .vertices
            .iter()
            .any(|vertex| { (plan.frame.local(vertex.truncate()).y - deck_end).abs() < 0.01 })
    );
}

#[test]
fn next_harbour_site_is_ranked_by_distance_to_the_existing_landfall() {
    let bounds = [Vec2::new(-124., BOUNDS[0].y), Vec2::new(124., BOUNDS[1].y)];
    let bent_coast = |point: Vec2| {
        let shore_y = point.x * if point.x < 0. { 0.15 } else { 0.02 };
        coast(point - Vec2::Y * shore_y)
    };
    let old = find_coastal_pier(0., SEA, bounds, &bent_coast, &|_| true, Some).unwrap();
    assert!(old.shore.x.abs() < 0.01);
    let harbour = find_coastal_harbour(0., SEA, bounds, &bent_coast, &|_| true, |plan| {
        (plan.layout.shore.distance(old.shore) > 1.).then_some(plan)
    })
    .unwrap();
    // Those sites tie in easting distance, but the positive one is closer in 2D.
    assert!((harbour.layout.shore.x - 2.).abs() < 0.01);
}

#[test]
fn berth_cut_supports_the_shallow_corner_and_rejects_dry_support() {
    let plan = harbour();
    let corner = plan.frame.point(-7., plan.berth_start);
    let survey_height = |point: Vec2| {
        coast(point).map(|height| height.max((-0.136 - point.distance(corner) * 0.14).min(0.)))
    };
    assert!(plan.wet_envelope(&Survey {
        sea_level: SEA,
        bounds: BOUNDS,
        sample: &survey_height
    }));
    for offset in [Vec2::ZERO, Vec2::new(0.8, 1.5), Vec2::new(-0.8, 1.5)] {
        let point = corner + offset;
        assert!(plan.bed_height(point, survey_height(point).unwrap()) <= -BERTH_SUPPORT_DEPTH);
    }
    let outside_bow = plan.frame.point(-8.7, plan.berth_start - 1.);
    let dry_support = |point: Vec2| {
        if point.distance(outside_bow) < 0.8 {
            Some(0.11)
        } else {
            survey_height(point)
        }
    };
    assert!(!plan.wet_envelope(&Survey {
        sea_level: SEA,
        bounds: BOUNDS,
        sample: &dry_support
    }));
}

#[test]
fn swept_hull_and_rowboat_have_room_to_back_out_turn_and_depart() {
    // The controller surveys a 34 × 12 m rectangle. The 5.3 × 2.05 m tender
    // leads by up to 22.5 m before settling on a 19.5 m turning orbit.
    let plan = harbour();
    let turn = plan.frame.local(plan.layout.berth.approach.truncate());
    let mooring = plan.frame.local(plan.layout.berth.position.truncate());
    for y in stations(mooring.y, plan.mouth + 12., 1.) {
        for point in [Vec2::new(-6., y + 17.), Vec2::new(6., y - 17.)] {
            assert!(plan.clear_of_walls(point));
            assert!(plan.depth(point.x, point.y) >= MIN_DEPTH);
        }
    }
    for angle in 0..=36_u16 {
        let (sin, cos) = (f32::from(angle) * 10.).to_radians().sin_cos();
        let heading = Vec2::new(sin, cos);
        for [across, along] in [[-6., -17.], [6., -17.], [-6., 17.], [6., 17.]] {
            let corner = heading * along + heading.perp() * across;
            let point = turn + corner + corner.normalize() * 2.2;
            assert!(plan.clear_of_walls(point));
            assert!(plan.depth(point.x, point.y) >= MIN_DEPTH);
            assert!(point.y - plan.frame.local(plan.layout.end).y > 0.);
        }
        let tender = turn + heading * TURNING_RADIUS;
        assert!(plan.clear_of_walls(tender));
        assert!(plan.depth(tender.x, tender.y) >= MIN_DEPTH);
    }
}

#[test]
fn cut_extends_through_a_shoal_beyond_the_mouth_into_deep_open_water() {
    let shelf = |point: Vec2| {
        if (-149. ..=-130.).contains(&point.y) {
            Some(-0.5)
        } else {
            coast(point)
        }
    };
    let plan = find_coastal_harbour(0., SEA, BOUNDS, &shelf, &|_| true, Some).unwrap();
    assert!(plan.exit_fade() >= 149.);
    assert!(plan.bed_height(Vec2::new(plan.frame.origin.x, -140.), -0.5) <= -DREDGED_DEPTH + 0.01);
    let open_sea = plan.frame.point(0., plan.exit_fade() + EXIT_BLEND + 1.);
    assert!((plan.bed_height(open_sea, -8.) + 8.).abs() < f32::EPSILON);
    let shore = plan.frame.point(0., -5.);
    assert!((plan.bed_height(shore, 1.) - 1.).abs() < f32::EPSILON);
    let deep_in_harbour = plan.layout.berth.approach.truncate();
    assert!((plan.bed_height(deep_in_harbour, -12.) + 12.).abs() < f32::EPSILON);
}

#[test]
fn works_survey_keeps_the_existing_straight_harbour() {
    let (plan, route) = find_coastal_harbour_with_works(
        0.,
        SEA,
        BOUNDS,
        &coast,
        &|_| true,
        &|_| false,
        |plan, route| Some((plan, route)),
    )
    .unwrap();
    assert_eq!(plan, harbour());
    assert!(route.is_none());
}

#[test]
fn sheltered_survey_leaves_a_flat_beach_for_the_open_coast_fallback() {
    let found = find_sheltered_harbour_with_works(
        0.,
        SEA,
        BOUNDS,
        &coast,
        &|_| true,
        &|_| true,
        |plan, _| Some(plan),
    );
    assert!(found.is_none());
}

#[test]
fn production_search_offers_each_landing_once_and_stops_when_accepted() {
    let mut shores = Vec::new();
    let found = find_coastal_harbour_with_works(
        0.,
        SEA,
        BOUNDS,
        &coast,
        &|_| true,
        &|_| true,
        |plan, _| {
            let shore = plan.layout.shore;
            assert!(shores.iter().all(|&p| shore.distance(p) >= LANDING_SPACING));
            shores.push(shore);
            (shores.len() == 3).then_some(shore)
        },
    );
    assert_eq!(shores.len(), 3);
    assert_eq!(found, shores.last().copied());
}

#[test]
fn starting_harbour_prefers_a_recess_and_traces_from_the_offset_mouth() {
    let bounds = [Vec2::new(-420., -360.), Vec2::new(420., 440.)];
    let recess = |point: Vec2| {
        // Two headlands extend 310 m south from the back of a 250 m wide bay.
        let bank = (point.x.abs() - 125.).min(point.y);
        coast(Vec2::new(point.x, (point.y - 310.).max(bank)))
    };
    let (plan, channel) = find_coastal_harbour_with_works(
        300.,
        SEA,
        bounds,
        &recess,
        &|_| true,
        &|_| true,
        |plan, route| Some((plan, route)),
    )
    .expect("the bay has a landward beach and a clear exit");
    let channel = channel.expect("sheltered sites need a surveyed course even in deep water");
    assert!(plan.layout.shore.y > 250., "{:?}", plan.layout.shore);
    assert!(plan.layout.shore.x.abs() < 125.);
    let join = plan.frame.point(0., plan.channel_join());
    assert!(channel.release_waypoints()[0].distance(join) < 0.01);
    let staged = |point| Some(channel.bed_height(point, plan.bed_height(point, recess(point)?)));
    assert!(plan.certify(&staged));
    assert!(channel.certify(&staged));
}

#[test]
fn a_diagonal_bank_uses_the_inlet_axis_for_the_berth_and_channel_join() {
    let bounds = [Vec2::new(-400., -550.), Vec2::new(650., 450.)];
    let axis = Vec2::new(1., -1.).normalize();
    let slope = |p: Vec2| coast(Vec2::new(0., -p.dot(axis)));
    let survey = Survey {
        sea_level: SEA,
        bounds,
        sample: &slope,
    };
    let site = inlets::Landing {
        shore: Vec2::ZERO,
        axis,
        trace: vec![axis * 140., axis * 300., Vec2::new(220., bounds[0].y)],
    };
    let (plan, channel) = fit_harbour(
        &survey,
        site.shore,
        &|_| true,
        Some(&|_| true),
        Some(&site),
        &mut 1,
    )
    .expect("the diagonal bank can be reached head-on");
    assert!(plan.layout.axis.dot(axis) > 0.9999);
    assert!(plan.layout.berth.heading.dot(-axis) > 0.9999);
    let join = channel.unwrap().release_waypoints()[0];
    assert!(join.distance(plan.frame.point(0., plan.channel_join())) < 0.01);
}

#[test]
fn an_unusable_trace_cannot_spend_all_the_channel_attempts_at_one_site() {
    let survey = Survey {
        sea_level: SEA,
        bounds: BOUNDS,
        sample: &coast,
    };
    let shore = survey.shore(0., BOUNDS[0].y, BOUNDS[1].y).unwrap();
    let inlet = inlets::Landing {
        shore,
        axis: Vec2::NEG_Y,
        trace: Vec::new(),
    };
    let mut routes = INLET_ROUTES;
    assert!(
        fit_harbour(
            &survey,
            shore,
            &|_| true,
            Some(&|_| true),
            Some(&inlet),
            &mut routes
        )
        .is_none()
    );
    assert_eq!(routes, INLET_ROUTES - ROUTES_PER_SITE);
}

#[test]
fn obstructed_exit_bends_around_shelf_from_the_preferred_harbour() {
    let bounds = [Vec2::new(-185., -350.), Vec2::new(185., 65.)];
    let shelf = |point: Vec2| {
        if (-295. ..=-270.).contains(&point.y) && point.x.abs() <= 110. {
            Some(-0.5)
        } else {
            coast(point)
        }
    };
    let (plan, route) = find_coastal_harbour_with_works(
        0.,
        SEA,
        bounds,
        &shelf,
        &|_| true,
        &|_| true,
        |plan, route| Some((plan, route)),
    )
    .expect("a course around the outside shelf should fit");
    let route = route.expect("the outside shelf blocks the straight reach");
    assert!(plan.layout.shore.x.abs() < 0.01, "{:?}", plan.layout.shore);
    let outlet = route.release_waypoints();
    assert!(outlet[0].distance(plan.frame.point(0., plan.channel_join())) < 0.01);
    assert!(outlet.last().unwrap().x.abs() > 110.);
    assert!(route.excavation_bounds().is_none());
    let staged = |point| {
        let basin_bed = plan.bed_height(point, shelf(point)?);
        Some(route.bed_height(point, basin_bed))
    };
    assert!(plan.certify(&staged));
    assert!(route.certify(&staged));
    let turning_area = plan.layout.berth.approach.truncate();
    let damaged = |point: Vec2| {
        if point.distance(turning_area) < 1. {
            Some(-2.)
        } else {
            staged(point)
        }
    };
    assert!(!plan.certify(&damaged));
    assert!(route.certify(&damaged));
}

#[test]
fn outside_dredging_connects_the_basin_through_a_submerged_sill() {
    let base = harbour();
    let plan = HarbourPlan {
        exit: HarbourExit::Channel,
        ..base
    };
    let bounds = [Vec2::new(BOUNDS[0].x, -415.), BOUNDS[1]];
    let sill = |point: Vec2| {
        if (-265. ..=-250.).contains(&point.y) {
            Some(-1.)
        } else {
            coast(point)
        }
    };
    let survey = Survey {
        sea_level: SEA,
        bounds,
        sample: &sill,
    };
    assert!(find_natural_water(&survey, plan.frame, plan.mouth).is_none());
    let route = fit_outside_channel(&survey, &plan, &|_| true, None, &mut 1)
        .expect("the submerged sill can be dredged before the open-water reach");
    assert!(route.excavation_bounds().is_some());
    let basin_bed = |point| Some(plan.bed_height(point, sill(point)?));
    assert!(!route.certify(&basin_bed));
    let final_bed = |point| Some(route.bed_height(point, basin_bed(point)?));
    assert!(plan.certify(&final_bed));
    assert!(route.certify(&final_bed));
}

#[test]
fn channel_basin_preserves_dry_ground_and_honours_cut_exclusions() {
    let base = harbour();
    let plan = HarbourPlan {
        exit: HarbourExit::Channel,
        ..base
    };
    let turning_area = plan.layout.berth.approach.truncate();
    let dry_bump = |point: Vec2| {
        if point.distance(turning_area) < 2. {
            Some(0.05)
        } else {
            coast(point)
        }
    };
    for ground in [SEA, 0.05] {
        assert!((plan.bed_height(turning_area, ground) - ground).abs() < f32::EPSILON);
    }
    let survey = Survey {
        sea_level: SEA,
        bounds: BOUNDS,
        sample: &dry_bump,
    };
    assert!(!plan.wet_envelope(&survey));

    let wet_bump = |point: Vec2| {
        if point.distance(turning_area) < 2. {
            Some(-0.5)
        } else {
            coast(point)
        }
    };
    let survey = Survey {
        sea_level: SEA,
        bounds: BOUNDS,
        sample: &wet_bump,
    };
    assert!(plan.wet_envelope(&survey));
    let cut_allowed = |point: Vec2| point.distance(turning_area) > 2.;
    let trace = [
        plan.frame.point(0., plan.channel_join()),
        Vec2::new(0., BOUNDS[0].y),
    ];
    for guide in [None, Some(trace.as_slice())] {
        let mut routes = 1;
        assert!(fit_outside_channel(&survey, &plan, &cut_allowed, guide, &mut routes).is_none());
        assert_eq!(
            routes, 1,
            "protected basins must fail before searching a route"
        );
    }
}

#[test]
fn shelter_fades_around_the_wall_and_out_through_the_mouth() {
    let plan = harbour();
    assert!(
        plan.wave_shelter(plan.layout.berth.position.truncate())
            .suppression
            > 0.999
    );
    assert!(
        plan.wave_shelter(plan.layout.berth.approach.truncate())
            .suppression
            > 0.999
    );
    let east = plan.walls[1].easting_at(70.);
    let shelter = |offset| plan.wave_shelter(plan.frame.point(east + offset, 70.));
    assert!(
        shelter(5.).suppression > 0.90,
        "shelter extends outside the wall"
    );
    assert!(
        (0.1..0.8).contains(&shelter(9.).suppression),
        "steep exterior taper"
    );
    assert!(shelter(9.).wall_distance < 12.);
    assert!(shelter(18.).suppression < 0.001);
    assert!(shelter(60.).wall_distance >= 128.);
    let mut sheltered = 1.;
    for along in stations(plan.mouth - 12., plan.mouth + 15., 1.) {
        let wave = plan.wave_shelter(plan.frame.point(0., along)).suppression;
        assert!((0. ..=sheltered).contains(&wave));
        sheltered = wave;
    }
    assert!(sheltered < 0.001);
}

#[test]
fn walls_embed_in_the_ground_with_closed_caps_and_finite_uvs() {
    let plan = harbour();
    let dredged = |point| Some(plan.bed_height(point, coast(point)?));
    let mesh = plan.wall_mesh(&dredged).unwrap();
    assert_eq!(mesh.vertices.len(), mesh.normals.len());
    assert_eq!(mesh.vertices.len(), mesh.uv.len());
    assert!(mesh.uv.iter().all(|uv| uv.is_finite()));
    assert!(mesh.normals.iter().all(|normal| normal.is_normalized()));
    let mouth_half_width = mesh
        .vertices
        .iter()
        .map(|vertex| plan.frame.local(vertex.truncate()).x.abs())
        .fold(f32::INFINITY, f32::min);
    assert!(mouth_half_width >= 17.);
    let mut edges = HashMap::new();
    for &triangle in mesh.triangles.as_chunks::<3>().0 {
        let vertices = triangle.map(|i| mesh.vertices[i as usize]);
        let geometric = (vertices[1] - vertices[0])
            .cross(vertices[2] - vertices[0])
            .normalize();
        assert!(geometric.dot(mesh.normals[triangle[0] as usize]) > 0.999);
        for (start, end) in [(0, 1), (1, 2), (2, 0)] {
            let mut key = [vertices[start], vertices[end]].map(|v| v.to_array().map(f32::to_bits));
            key.sort_unstable();
            *edges.entry(key).or_insert(0_u16) += 1;
        }
    }
    assert!(edges.values().all(|&uses| uses == 2));
    assert!(
        mesh.vertices
            .iter()
            .all(|point| inside(point.truncate(), BOUNDS))
    );
    for clearance in plan.wall_clearances() {
        clearance.validate().unwrap();
        let centre = Vec2::from_array(clearance.centre);
        assert!(mesh.vertices.iter().any(|point| {
            point.truncate().distance(centre) < 10. && point.z < coast(point.truncate()).unwrap()
        }));
    }
}

#[test]
fn refuses_a_breakwater_or_bed_cut_that_crosses_the_tile_boundary() {
    let east_west = [Vec2::new(-30., BOUNDS[0].y), Vec2::new(30., BOUNDS[1].y)];
    let north_south = [Vec2::new(BOUNDS[0].x, -120.), BOUNDS[1]];
    for bounds in [east_west, north_south] {
        assert!(find_coastal_harbour(0., SEA, bounds, &coast, &|_| true, Some).is_none());
    }
}

impl HarbourPlan {
    fn depth(&self, x: f32, y: f32) -> f32 {
        let point = self.frame.point(x, y);
        self.sea() - self.bed_height(point, coast(point).unwrap())
    }

    fn clear_of_walls(&self, point: Vec2) -> bool {
        self.walls.iter().all(|wall| wall.distance_to(point) >= 4.)
    }
}

#[test]
fn lighthouse_has_a_level_apron_and_faces_back_along_the_walk() {
    let plan = harbour();
    let light = plan.lighthouse();
    let wall = plan.wall_mesh(&coast).unwrap();
    let mut nav = Mesh::default();
    plan.append_wall_navigation(&mut nav);
    assert!(light.facing.is_normalized());
    assert!(light.facing.dot(plan.layout.axis) < 0.);
    assert!(plan.frame.local(light.position.truncate()).x < -CHANNEL_HALF_WIDTH - 4.);
    assert!(plan.frame.local(light.position.truncate()).y > plan.mouth - 6.);
    assert_landing(light, &wall, &nav);
}

pub(super) fn assert_landing(light: LighthouseSite, wall: &Mesh, nav: &Mesh) {
    let deck_at = |mesh: &Mesh, point: Vec2| {
        mesh.triangles.as_chunks::<3>().0.iter().any(|tri| {
            let vertices = tri.map(|i| mesh.vertices[i as usize]);
            if vertices
                .iter()
                .any(|v| (v.z - light.position.z).abs() > 0.001)
            {
                return false;
            }
            let [a, b, c] = vertices.map(|v| v.truncate() - point);
            a.perp_dot(b) >= -0.001 && b.perp_dot(c) >= -0.001 && c.perp_dot(a) >= -0.001
        })
    };
    // 5.5 m diameter tower, plus at least a metre clear on all sides.
    let centre = light.position.truncate();
    for i in 0_u16..24 {
        let angle = f32::from(i) * std::f32::consts::TAU / 24.;
        assert!(deck_at(wall, centre + Vec2::from_angle(angle) * 3.8));
    }
    for distance in [0., 2., 3.1, 6., 8.] {
        let point = centre + light.facing * distance;
        assert!(deck_at(wall, point));
        assert_eq!(deck_at(nav, point), distance > 3.);
    }
}
