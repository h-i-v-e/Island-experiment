use motu_flag::{Clip, Design, Fit, Layer, Layout, Outline, Shape, render, run_command};
use std::io::Cursor;

const HARBOUR: &[u8] = include_bytes!("../examples/harbour-guard.json");
const FLAG: &[u8] = include_bytes!("../../flag-examples/player-flag.svg");
const MOTH: &[u8] = include_bytes!("../../flag-examples/player-moth.svg");

#[test]
fn saved_layers_roundtrip_and_use_local_placement() {
    let design = Design::from_json(HARBOUR).unwrap();
    let payload = run_command(br#"{"op":"validate"}"#, HARBOUR).unwrap();
    assert_eq!(Design::from_json(&payload).unwrap(), design);
    let original = run_command(br#"{"op":"svg"}"#, &payload).unwrap();
    let svg = render(&design, Layout::Original).unwrap();
    assert_eq!(original, svg.as_str().as_bytes());
    let pixels = svg.pixmap(300, 200).unwrap();
    let color = |x, y| pixels.pixel(x, y).unwrap();
    assert_eq!(color(0, 0).green(), 0x51);
    assert_eq!(color(0, 100).blue(), 0x3f);
    // The tower's surrounding sky stays inside the roundel.
    assert_eq!(color(80, 30), color(0, 0));
    assert_eq!(color(150, 31), color(0, 100));
}

#[test]
fn texture_preserves_profile_and_embeds_straight_srgb_with_edge_color() {
    let mut d = Design::from_json(HARBOUR).unwrap();
    for (layout, height) in [(Layout::Original, 120), (Layout::Explorer, 100)] {
        let png = render(&d, layout).unwrap().png(180).unwrap();
        let reader = png::Decoder::new(Cursor::new(png)).read_info().unwrap();
        let info = reader.info();
        assert_eq!((info.width, info.height), (180, height));
        assert_eq!(info.color_type, png::ColorType::Rgb);
        assert!(info.srgb.is_some());
    }
    d.outline = Outline::Swallowtail;
    let svg = render(&d, Layout::Explorer).unwrap();
    let png = svg.png(180).unwrap();
    let mut reader = png::Decoder::new(Cursor::new(png)).read_info().unwrap();
    let mut bytes = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut bytes).unwrap();
    assert_eq!(info.color_type, png::ColorType::Rgba);
    let row = &bytes[50 * 180 * 4..51 * 180 * 4];
    assert_eq!(row[3], 255);
    assert_eq!(row.last(), Some(&0));
    let edge = row.chunks_exact(4).find(|p| p[3] == 0).unwrap();
    assert!(edge[..3].iter().any(|&v| v > 0));
    assert!(svg.png(0).is_err() && svg.png(4097).is_err());
}

#[test]
fn both_imports_reopen_and_export_through_the_command_interface() {
    let flag = run_command(br#"{"op":"import","mode":"flag"}"#, FLAG).unwrap();
    let base = Design::from_json(&flag).unwrap();
    let add = serde_json::json!({"op":"import","mode":"emblem","trim":true,"design":base});
    let custom = run_command(&serde_json::to_vec(&add).unwrap(), MOTH).unwrap();
    let stored = run_command(br#"{"op":"validate"}"#, &custom).unwrap();
    assert_eq!(stored, custom);
    let mut design = Design::from_json(&stored).unwrap();
    assert_eq!(design.assets.len(), 2);
    let expected = render(&design, Layout::Explorer).unwrap().png(180).unwrap();
    let png = br#"{"op":"png","width":180}"#;
    assert_eq!(run_command(png, &stored).unwrap(), expected);
    let Shape::Vector { fit, .. } = &mut design.layers[0].shape else {
        panic!()
    };
    *fit = Fit::Cover;
    let cropped = render(&design, Layout::Explorer)
        .unwrap()
        .pixmap(180, 100)
        .unwrap();
    assert_eq!(cropped.pixel(179, 50).unwrap().alpha(), 255);
    let inline = serde_json::json!({"op":"svg","design":design});
    assert!(run_command(&serde_json::to_vec(&inline).unwrap(), &stored).is_err());
}

#[test]
fn labels_are_inert_and_hidden_layers_are_validated() {
    let mut d = Design::from_json(HARBOUR).unwrap();
    d.name = "Ships & </title><script/>".into();
    d.layers[0].id = "test\" onload=\"hello".into();
    let svg = render(&d, Layout::Explorer).unwrap();
    let doc = roxmltree::Document::parse(svg.as_str()).unwrap();
    assert!(
        !doc.descendants()
            .any(|n| n.has_tag_name("script") || n.has_attribute("onload"))
    );
    d.layers[0].visible = false;
    d.layers[0].paints[0] = "unknown".into();
    assert!(d.validate().is_err());
    d.layers[0].paints[0] = "night".into();
    d.layers[0].id = "watchtower".into();
    assert!(d.validate().is_err());
    d.layers[0].id = "horizon".into();
    d.layers[0].x = f64::NAN;
    assert!(d.validate().is_err());
}

#[test]
fn complex_designs_can_preview_but_excessive_nesting_or_texture_work_is_rejected() {
    let mut d = Design::default();
    d.layers
        .push(Layer::new("field", Shape::Field, &["#AB913F"]));
    for n in 1..=9 {
        let inner = std::mem::take(&mut d.layers);
        d.layers.push(Layer::new(
            format!("ring-{n}"),
            Shape::Group {
                clip: Clip::Circle,
                layers: inner,
            },
            &[],
        ));
        if n == 8 {
            let svg = render(&d, Layout::Explorer).unwrap();
            assert!(svg.pixmap(90, 50).is_ok());
            assert!(
                svg.pixmap(4096, 4096)
                    .unwrap_err()
                    .to_string()
                    .contains("texture size")
            );
        }
    }
    assert!(
        d.validate()
            .unwrap_err()
            .to_string()
            .contains("eight levels")
    );
}
