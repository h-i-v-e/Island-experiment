use motu_flag::motifs::{IDS, draw, options};
use resvg::{tiny_skia, usvg};
use std::collections::{BTreeMap, BTreeSet};

const PALETTE: [&str; 4] = ["#F8C055", "#E05739", "#FFF0CB", "#182945"];

fn image(id: &str, parts: &BTreeMap<String, String>) -> tiny_skia::Pixmap {
    let fragment = draw(id, &PALETTE, parts).unwrap();
    assert!(!fragment.contains(" id="));
    assert!(!fragment.contains("href="));
    // Leave a margin outside the intended artwork to catch overshooting points
    // and strokes that would disappear when placed against a panel edge.
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="240" height="240" viewBox="-120 -120 240 240">{fragment}</svg>"#
    );
    let tree = usvg::Tree::from_str(&svg, &Default::default(), &Default::default()).unwrap();
    let mut pixmap = tiny_skia::Pixmap::new(240, 240).unwrap();
    resvg::render(
        &tree,
        tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    let mut visible = 0;
    for (index, pixel) in pixmap.pixels().iter().enumerate() {
        if pixel.alpha() == 0 {
            continue;
        }
        let (x, y) = (index % 240, index / 240);
        assert!(
            (20..220).contains(&x) && (20..220).contains(&y),
            "{id} {parts:?} extends outside the 200-unit square at {x}, {y}"
        );
        visible += 1;
    }
    assert!(visible > 1000, "{id} lacks a visible silhouette");
    pixmap
}

#[test]
fn catalogue_and_its_choices_render_without_clipping() {
    assert_eq!(IDS.iter().collect::<BTreeSet<_>>().len(), IDS.len());
    for &id in IDS {
        let default = image(id, &BTreeMap::new());
        for &(slot, choices) in options(id) {
            for (index, choice) in choices.iter().enumerate() {
                let variant = image(id, &BTreeMap::from([(slot.into(), (*choice).into())]));
                assert_eq!(
                    default == variant,
                    index == 0,
                    "{id}: {slot}={choice} should match the default only for the first option"
                );
            }
        }
    }
}

#[test]
fn all_charges_can_share_a_single_reimportable_standalone_svg() {
    let mut svg = String::from(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="200" viewBox="-100 -100 200 200">"#,
    );
    for id in IDS {
        svg.push_str(&draw(id, &PALETTE, &BTreeMap::new()).unwrap());
    }
    svg.push_str("</svg>");
    let asset = motu_flag::import_svg(svg.as_bytes()).unwrap();
    assert_eq!((asset.width, asset.height), (200., 200.));
    assert_eq!(asset.colors.len(), PALETTE.len());
}

#[test]
fn untrusted_slot_names_values_and_paints_never_become_markup() {
    let bad = "x\" onload=\"bad";
    let parts = BTreeMap::new();
    assert!(draw(bad, &PALETTE, &parts).is_err());
    assert!(draw("star", &[bad; 4], &parts).is_err());
    for (slot, value) in [("wings", bad), (bad, "spread")] {
        assert!(
            draw(
                "eagle",
                &PALETTE,
                &BTreeMap::from([(slot.into(), value.into())])
            )
            .is_err()
        );
    }
}
