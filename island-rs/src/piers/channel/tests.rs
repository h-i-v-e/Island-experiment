use super::*;

const BOUNDS: [Vec2; 2] = [Vec2::ZERO, Vec2::new(360., 340.)];
const START: Vec2 = Vec2::new(125., 270.);

fn plan(sample: &impl Fn(Vec2) -> Option<f32>) -> Option<DredgedChannel> {
    plan_channel(START, -Vec2::Y, 0., BOUNDS, sample, &|_| true)
}

#[test]
fn deep_straight_course_releases_in_open_water_without_earthworks() {
    let sample = |_: Vec2| Some(-9.);
    let channel = plan(&sample).unwrap();
    assert_eq!(channel.excavation_bounds(), None);
    assert_eq!(channel.excavation_cost(), 0.);
    assert_eq!(channel.release_waypoints().first().copied(), Some(START));
    assert_eq!(
        channel.release_waypoints().last().copied(),
        Some(START - Vec2::Y * RELEASE_DISTANCE),
    );
    assert!(channel.certify(&sample));
    assert_eq!(channel.route.last().unwrap().end().point.y, BOUNDS[0].y);
}

#[test]
fn certifies_a_twenty_two_metre_straight_and_checks_both_edges() {
    let sample = |point: Vec2| ((point.x - START.x).abs() <= 11.).then_some(-8.);
    let channel = plan(&sample).unwrap();
    assert!(channel.certify(&sample));
    for edge in [START.x - 11., START.x + 11.] {
        assert!(!channel.certify(&|point| ((point.x - edge).abs() > 0.01).then_some(-8.)));
    }
}

#[test]
fn surveys_the_outer_bend_and_tapers_the_excavation_on_either_side() {
    let approach = Leg {
        start: Pose {
            point: START,
            bearing: BEARING_STEP,
        },
        end_bearing: BEARING_STEP,
        length: STEP_LENGTH,
    };
    let mut route = direct_route(approach.end(), BOUNDS[0].y).unwrap();
    route.insert(0, approach);
    let survey = ChannelSurvey {
        sea_level: 0.,
        bounds: BOUNDS,
        sample: &|_| Some(-8.),
        cut_allowed: &|_| true,
    };
    let (channel, _) = survey.finish(route, false).unwrap();
    let bend = channel.route[1].at(7.);
    let outer = bend.point + direction(bend.bearing).perp() * 13.;
    assert!(!channel.certify(&|point| (point.distance(outer) > 0.05).then_some(-8.)));

    for (index, widths) in [(0, [11., 12., 13.]), (1, [13.; 3]), (2, [13., 12., 11.])] {
        let leg = channel.route[index];
        let width = Width::on_route(&channel.route, index);
        let cut = Cut::new(leg, width);
        for (along, half_width) in [0., 7., 14.].into_iter().zip(widths) {
            assert!((width.half_at(along, leg.length) - half_width).abs() < 0.001);
            let pose = leg.at(along);
            let across = direction(pose.bearing).perp();
            let plateau = half_width + PLATEAU_MARGIN;
            assert!(cut.blend(pose.point + across * (plateau - 0.01)) > 0.999);
            let bank = cut.blend(pose.point + across * (plateau + BANK_WIDTH * 0.5));
            assert!((bank - 0.5).abs() < 0.001, "{bank}");
            assert!(cut.blend(pose.point + across * (plateau + BANK_WIDTH + 0.01)) < 0.001);
        }
    }
}

#[test]
fn release_waypoints_never_end_in_a_duplicate_or_tiny_remainder() {
    // A bend just longer than a multiple of 4 m and release just past a
    // 14 m leg boundary both used to append a near-duplicate position.
    let bend = Leg {
        start: Pose {
            point: START,
            bearing: BEARING_STEP,
        },
        end_bearing: 0.,
        length: 16.001,
    };
    let first = Leg {
        start: bend.end(),
        end_bearing: 0.,
        length: STEP_LENGTH,
    };
    let last = Leg {
        start: first.end(),
        end_bearing: 0.,
        length: 100.,
    };
    for distance in [14.001, 16.001, 20.] {
        let release_y = first.start.point.y - distance;
        let points = waypoints(&[bend, first, last], release_y);
        assert_eq!(points[0], START);
        assert!((points.last().unwrap().y - release_y).abs() < 0.001);
        assert!(points.windows(2).all(|pair| {
            let spacing = pair[0].distance(pair[1]);
            spacing * spacing >= 0.001 && spacing <= WAYPOINT_STEP + 0.001
        }));
    }
}

#[test]
fn follows_an_offset_sideways_trace_around_a_dry_headland_then_dredges_a_sill() {
    // The sea survey is offset from the berth centre and the reef blocks
    // every immediate turn south. Only the last reach is naturally deep.
    let trace = [
        Vec2::new(120., 260.),
        Vec2::new(225., 260.),
        Vec2::new(260., 248.),
        Vec2::new(280., 215.),
        Vec2::new(280., 0.),
    ];
    let sample = |point: Vec2| {
        Some(if point.x < 237. && (90. ..250.).contains(&point.y) {
            1.
        } else if (132. ..160.).contains(&point.y) {
            -3.
        } else {
            -9.
        })
    };
    let fit =
        |allow: bool| plan_traced_channel(START, Vec2::X, 0., BOUNDS, &sample, &|_| allow, &trace);
    let channel = fit(true).unwrap();
    assert!(channel.route[..3].iter().all(|leg| leg.bend() == 0.));
    assert!(
        channel
            .route
            .iter()
            .all(|leg| leg.bend().abs() <= BEARING_STEP + 1e-6)
    );
    assert!(channel.route.last().unwrap().straight_south());
    assert!(channel.excavation_cost() > 0.);
    assert!(channel.certify(&|point| sample(point).map(|bed| channel.bed_height(point, bed))));
    assert_eq!(fit(true), Some(channel));
    assert!(fit(false).is_none());
}

#[test]
fn keeps_a_straight_tow_on_both_rounded_grid_axes_and_oblique_berths() {
    for angle in [30.000_02_f32, 38., 60.] {
        let outward = Vec2::from_angle(angle.to_radians()).rotate(-Vec2::Y);
        let bend = START + outward * if angle > 50. { 5. } else { 100. };
        let trace = [START, bend, Vec2::new(bend.x + 12., 0.)];
        let channel = plan_traced_channel(
            START,
            outward,
            0.,
            BOUNDS,
            &|_| Some(-9.),
            &|_| true,
            &trace,
        )
        .unwrap();
        assert!(channel.route[..3].iter().all(|leg| leg.bend() == 0.));
        assert!(channel.route[2].end().point.distance(START + outward * 42.) < 0.001);
    }
}

#[test]
fn immediate_turn_remains_available_when_a_straight_handoff_hits_land() {
    let trace = [START, Vec2::new(180., 230.), Vec2::new(180., 0.)];
    let shore = |point: Vec2| Some(if point.x >= 201. { 2. } else { -10. });
    let route = plan_traced_channel(START, Vec2::X, 0., BOUNDS, &shore, &|_| true, &trace)
        .expect("a tow around the headland fits even without a release straight");
    assert!(route.route[..3].iter().any(|leg| leg.bend().abs() > 0.01));
    assert!(route.certify(&shore));
}

#[test]
fn bounded_trace_search_rejects_an_impassable_exit_and_invalid_traces() {
    let soundings = std::cell::Cell::new(0);
    let sample = |point: Vec2| {
        soundings.set(soundings.get() + 1);
        (point.y > 100.).then_some(-9.)
    };
    let fit = |trace: &[Vec2]| {
        plan_traced_channel(START, -Vec2::Y, 0., BOUNDS, &sample, &|_| true, trace)
    };
    assert!(fit(&[]).is_none());
    assert!(fit(&[START, START]).is_none());
    assert!(fit(&[START, Vec2::NAN]).is_none());
    assert_eq!(soundings.get(), 0);
    assert!(fit(&[START, Vec2::new(125., 0.)]).is_none());
    assert!(soundings.get() < 50_000, "{}", soundings.get());
}

#[test]
fn bends_into_a_natural_lateral_gap_through_the_shoal() {
    let sample = |point: Vec2| {
        let shallow = (104. ..=167.).contains(&point.y) && !(158. ..=204.).contains(&point.x);
        Some(if shallow { -2. } else { -9. })
    };
    let channel = plan(&sample).unwrap();
    assert_eq!(channel.excavation_bounds(), None);
    assert!(channel.certify(&sample));
    assert!(
        channel
            .release_waypoints()
            .iter()
            .any(|point| point.x >= 171. && point.y <= 165.)
    );
    assert!(channel.route.iter().any(|leg| leg.bend().abs() > 0.1));
    assert_eq!(plan(&sample), Some(channel));
}

#[test]
fn cuts_a_wet_bar_to_a_plateau_and_preserves_the_natural_exit() {
    let sample = |point: Vec2| {
        Some(if (112. ..=148.).contains(&point.y) {
            -2.
        } else {
            -8.
        })
    };
    let channel = plan(&sample).unwrap();
    let [min, max] = channel.excavation_bounds().unwrap();
    assert!(min.y >= OPEN_REACH);
    assert!(max.y < START.y);
    assert!(channel.excavation_cost() > 0.);
    assert!(!channel.certify(&sample));
    assert!(channel.certify(&|point| sample(point).map(|bed| channel.bed_height(point, bed))));

    let centre = channel
        .route
        .iter()
        .find_map(|leg| {
            let centre = leg.at(0.5 * leg.length).point;
            (sample(centre) == Some(-2.)).then_some(centre)
        })
        .unwrap();
    assert_eq!(channel.bed_height(centre, -2.), -BED_DEPTH);
    assert_eq!(channel.bed_height(centre, -9.), -9.);
    assert_eq!(channel.bed_height(centre, 0.), 0.);
    assert_eq!(channel.bed_height(Vec2::new(centre.x, 58.), -2.), -2.);
    assert!(channel.release_waypoints().last().unwrap().y >= OPEN_REACH - RELEASE_DISTANCE);
}

#[test]
fn refuses_to_cut_dry_land_missing_soundings_or_a_shallow_south_edge() {
    let barrier = |point: Vec2| (108. ..=155.).contains(&point.y);
    assert!(plan(&|point| Some(if barrier(point) { 1. } else { -8. })).is_none());
    assert!(plan(&|point| (!barrier(point)).then_some(-8.)).is_none());
    assert!(plan(&|point| Some(if point.y < 56. { -2. } else { -8. })).is_none());
    assert!(
        plan_channel(
            START,
            -Vec2::Y,
            0.,
            BOUNDS,
            &|p| Some(if barrier(p) { -2. } else { -8. }),
            &|p| !barrier(p),
        )
        .is_none()
    );
    assert!(
        plan_channel(START, -Vec2::Y, 0., BOUNDS, &|_| Some(-8.), &|p| p.y
            >= OPEN_REACH,)
        .is_some()
    );
}
