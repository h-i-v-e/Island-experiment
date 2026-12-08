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
