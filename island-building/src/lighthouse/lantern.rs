//! A ten-light iron lantern and weathered copper cap. The aperture is kept
//! identical at all distances for the runtime night material.
use super::{Builder, Facet, Plan, Ring, SIDES, Slot, half_width, lid, profile};

pub(super) const PANE_RADIUS: f32 = 1.32;
const PANES: u8 = 10;
const SILL: f32 = 0.72;
const HEAD: f32 = 2.12;

pub(super) fn generate(b: &mut Builder, plan: &Plan<'_>, level: u8) {
    let z = plan.r.wall_height;
    if level != 2 {
        railing(b, plan, level);
    }
    let sill = z + SILL;
    let head = z + HEAD;
    let iron = PANE_RADIUS + 0.06;
    let base = if level == 0 {
        PANE_RADIUS + 0.025
    } else {
        iron
    };
    profile(b, Slot::Interior, PANES, &[Ring(base, z), Ring(base, sill)]);
    if level == 0 {
        profile(
            b,
            Slot::Roof,
            PANES,
            &[
                Ring(iron + 0.04, z),
                Ring(iron + 0.04, z + 0.105),
                Ring(base, z + 0.15),
            ],
        );
        profile(
            b,
            Slot::Hardware,
            PANES,
            &[
                Ring(base, sill - 0.14),
                Ring(iron, sill - 0.11),
                Ring(iron, sill),
                Ring(base, sill),
            ],
        );
    }
    lid(b, Slot::Interior, PANES, Ring(base, sill), sill);
    profile(
        b,
        Slot::Glass,
        PANES,
        &[Ring(PANE_RADIUS, sill), Ring(PANE_RADIUS, head)],
    );
    if level < 2 {
        posts(b, PANES, PANE_RADIUS, [sill, head], 0.075, false);
        let middle = sill.midpoint(head);
        hoop(b, PANES, PANE_RADIUS + 0.03, middle, 0.05);
        lamp(b, sill, level);
    }
    cap(b, plan, head, level);
}

fn lamp(b: &mut Builder, sill: f32, level: u8) {
    let lip = sill + 0.48;
    if level == 0 {
        profile(
            b,
            Slot::Interior,
            PANES,
            &[
                Ring(0.30, sill),
                Ring(0.30, sill + 0.055),
                Ring(0.16, sill + 0.11),
                Ring(0.16, sill + 0.32),
                Ring(0.42, lip - 0.06),
            ],
        );
    } else {
        profile(
            b,
            Slot::Interior,
            PANES,
            &[Ring(0.2, sill), Ring(0.42, lip - 0.06)],
        );
    }
    profile(
        b,
        Slot::Hardware,
        PANES,
        &[Ring(0.42, lip - 0.06), Ring(0.45, lip)],
    );
    lid(b, Slot::Hardware, PANES, Ring(0.45, lip), lip);
}

fn railing(b: &mut Builder, plan: &Plan<'_>, level: u8) {
    let z = plan.r.wall_height;
    let radius = plan.tower.gallery_radius - 0.11;
    let hand = z + plan.tower.rail_height;
    posts(b, SIDES, radius, [z, hand], 0.048, level == 0);
    hoop(b, SIDES, radius, hand, 0.061);
    if level == 0 {
        hoop(b, SIDES, radius, z.midpoint(hand), 0.034);
    }
}

fn posts(b: &mut Builder, sides: u8, radius: f32, z: [f32; 2], width: f32, double: bool) {
    let half = width * 0.5;
    let corner = half_width(radius, sides);
    for i in 0..sides {
        let face = Facet::new(i, sides);
        let upright = |b: &mut Builder, x: f32| {
            face.block(
                b,
                Slot::Interior,
                [x - half, x + half],
                [radius - half, radius + half],
                z,
            );
        };
        upright(b, corner);
        if double {
            upright(b, 0.);
        }
    }
}

fn hoop(b: &mut Builder, sides: u8, radius: f32, z: f32, width: f32) {
    let half = width * 0.5;
    let inside = radius - half;
    let outside = radius + half;
    profile(
        b,
        Slot::Interior,
        sides,
        &[
            Ring(inside, z - half),
            Ring(outside, z - half),
            Ring(outside, z + half),
            Ring(inside, z + half),
            Ring(inside, z - half),
        ],
    );
}

fn cap(b: &mut Builder, plan: &Plan<'_>, head: f32, level: u8) {
    let roof = &plan.r.roof;
    let eave = PANE_RADIUS + roof.overhang;
    let rim = head + roof.thickness;
    let crown = rim + roof.rise;
    let top = plan.height();
    // Close the lantern ceiling when looking up through the panes from the pier.
    for i in 0..PANES {
        let [left, right] = Facet::new(i, PANES).ends(Ring(PANE_RADIUS, head));
        b.triangle(
            Slot::Interior,
            [right, left, [0., 0., head]],
            [[0., 0.], [1., 0.], [0.5, 1.]],
        );
    }
    profile(
        b,
        Slot::Interior,
        PANES,
        &[Ring(PANE_RADIUS, head), Ring(eave, head), Ring(eave, rim)],
    );
    if level == 2 {
        lid(b, Slot::Roof, PANES, Ring(eave, rim), top);
        return;
    }
    // Break the roof pitch just above its eaves, ending in a brass ventilator.
    let brim = Ring(eave - 0.18, rim + roof.rise * 0.16);
    profile(
        b,
        Slot::Roof,
        PANES,
        &[Ring(eave, rim), brim, Ring(0.185, crown)],
    );
    profile(
        b,
        Slot::Hardware,
        PANES,
        &[Ring(0.185, crown), Ring(0.185, crown + 0.12)],
    );
    if level == 0 {
        profile(
            b,
            Slot::Roof,
            PANES,
            &[Ring(0.185, crown + 0.12), Ring(0.225, crown + 0.12)],
        );
        lid(b, Slot::Roof, PANES, Ring(0.225, crown + 0.12), top);
    } else {
        lid(b, Slot::Roof, PANES, Ring(0.185, crown + 0.12), top);
    }
}
