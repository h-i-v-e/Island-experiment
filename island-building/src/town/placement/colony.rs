//! Inland villages start with an empty common, never a building or a river mouth.
use super::{
    BoxCollider, ClearanceRect, PlacementPose, Site, Streets, TownError, TownInput, TownOutput,
    TownSettings, Vec2, fitted_floor, overlaps_any, protected, roads, touches_river,
};

const COMMON_HALF_WIDTH: f32 = 5.;
const VILLAGE_RADIUS: f32 = 120.;

pub(in crate::town) fn common(
    input: &TownInput,
    settings: &TownSettings,
    flag: [f32; 2],
    reservations: &[ClearanceRect],
) -> Result<ClearanceRect, TownError> {
    let common = ClearanceRect {
        centre: flag,
        half_extents: [COMMON_HALF_WIDTH; 2],
        yaw: 0.,
    };
    if reservations.len() > 64
        || reservations.iter().any(|rect| {
            !rect.centre.iter().all(|v| v.is_finite())
                || !rect.half_extents.iter().all(|&v| v.is_finite() && v > 0.)
                || !rect.yaw.is_finite()
        })
    {
        return Err(TownError::InvalidInput(
            "colony reservations require up to 64 finite rectangles with positive extents".into(),
        ));
    }
    let mut samples = 120_000;
    if overlaps_any(&common, reservations)
        || protected(&common, input)
        || touches_river(&common, input, settings.river_margin)
        || fitted_floor(&common, input, settings, &mut samples, &|| false).is_none()
    {
        return Err(TownError::InvalidInput(
            "the flag needs a clear, dry, walkable 10 m square for the common".into(),
        ));
    }
    Ok(common)
}

/// Keep the complete construction footprint within the occupied-island swap area.
pub(in crate::town) fn within_boundary(output: &TownOutput, centre: [f32; 2]) -> bool {
    let inside = |rect: &ClearanceRect| {
        let [x, y] = rect.local(centre);
        (x.abs() + rect.half_extents[0]).hypot(y.abs() + rect.half_extents[1]) <= VILLAGE_RADIUS
    };
    output.clearance.iter().all(inside)
        && output
            .roads
            .iter()
            .all(|network| roads::clearance(network, 0.25).all(|rect| inside(&rect)))
}

/// Keep the largest connected street section with a walk to the common. The
/// last reservation is the common itself, so the walk may cross that one.
pub(super) fn streets(
    site: &Site<'_>,
    yaw: f32,
    rings: usize,
) -> Result<Option<(Streets, ClearanceRect)>, TownError> {
    let [x, y] = site.mouth.position;
    let pose = PlacementPose {
        origin: [x, y, 0.],
        yaw,
    };
    let extent = COMMON_HALF_WIDTH * std::f32::consts::SQRT_2;
    let bounds = BoxCollider {
        min: [-extent, -extent, 0.],
        max: [extent, extent, 0.],
    };
    let Some(layout) = roads::layout(
        bounds,
        pose,
        site.settings,
        site.input,
        site.reservations,
        rings,
        site.cancelled,
    )?
    else {
        return Ok(None);
    };
    let Some((_, reservations)) = site.reservations.split_last() else {
        return Ok(None);
    };
    let Some(height) = site.input.terrain.sample(x, y) else {
        return Ok(None);
    };
    let start = Vec2::new(x, y);
    let access = layout
        .inner_strips()
        .filter_map(|strip| {
            let end = strip.stations[strip.stations.len() / 2];
            let walk = roads::corridor(start, end.point, 0.8, 0.);
            if overlaps_any(&walk, reservations)
                || protected(&walk, site.input)
                || touches_river(&walk, site.input, site.settings.river_margin)
                || !roads::walkable_approach(
                    &layout.roads,
                    site.input,
                    site.settings,
                    start,
                    end.point,
                    height,
                    end.height,
                    0.55,
                )
            {
                return None;
            }
            let count = layout
                .roads
                .strips
                .iter()
                .filter(|other| layout.same_component(strip.start, other.start))
                .count();
            Some((count, strip.start, walk))
        })
        .max_by_key(|&(count, _, _)| count);
    Ok(access.map(|(_, root, walk)| (layout.finish(root), walk)))
}
