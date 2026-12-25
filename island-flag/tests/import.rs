use motu_flag::{import::fragment, import_svg};
use std::collections::BTreeMap;

const FLAG: &[u8] = include_bytes!("../../flag-examples/player-flag.svg");
const MOTH: &[u8] = include_bytes!("../../flag-examples/player-moth.svg");

fn drawing(content: &str) -> String {
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">{content}</svg>"#)
}

fn pixels(svg: &[u8]) -> Vec<u8> {
    let tree = resvg::usvg::Tree::from_str(
        std::str::from_utf8(svg).unwrap(),
        &Default::default(),
        &Default::default(),
    )
    .unwrap();
    let size = tree.size().to_int_size();
    let mut pixmap = resvg::tiny_skia::Pixmap::new(size.width(), size.height()).unwrap();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    pixmap.take()
}

#[test]
fn standalone_player_art_roundtrips_without_moving_the_canvas() {
    for (source, size) in [(FLAG, (900., 600.)), (MOTH, (600., 600.))] {
        let art = import_svg(source).unwrap();
        assert_eq!((art.width, art.height), size);
        assert!(!art.svg.contains("href="));
        assert!(art.colors.iter().any(|c| c == "#F5C35C"));
        let replayed = import_svg(art.svg.as_bytes()).unwrap();
        let input = pixels(source);
        let output = pixels(replayed.svg.as_bytes());
        assert_eq!(input.len(), output.len());
        let differing = input
            .iter()
            .zip(output)
            .filter(|(a, b)| a.abs_diff(*b) > 2)
            .count();
        assert!(
            differing * 1000 < input.len(),
            "{differing} channels changed"
        );
    }
}

#[test]
fn clips_and_gradients_are_local_to_each_recoloured_instance() {
    let svg = drawing(
        r##"<defs>
        <linearGradient id="tint"><stop stop-color="#FF3300" offset="0"/>
        <stop stop-color="blue" offset="1"/></linearGradient>
        <clipPath id="shield"><circle cx="50" cy="50" r="48"/></clipPath>
        </defs>
        <g data-name="player" clip-path="url(#shield)"><rect width="100" height="100"
        style="fill:url(#tint);stroke:#112233;stroke-width:9;stroke-dasharray:4 3"/></g>"##,
    );
    let art = import_svg(svg.as_bytes()).unwrap();
    assert!(!art.svg.contains("data-name"));
    assert!(art.colors.iter().any(|c| c == "#0000FF"));
    let map = BTreeMap::from([("#Ff3300".into(), "#00FF00".into())]);
    let green = fragment(&art, "badge", &map).unwrap();
    let red = fragment(&art, "canton", &BTreeMap::new()).unwrap();
    assert!(green.contains("#00FF00") && !green.contains("#FF3300"));
    assert!(red.contains("#FF3300"));
    let merged = drawing(&format!("{green}{red}"));
    import_svg(merged.as_bytes()).unwrap();
}

#[test]
fn accepts_absolute_sizes_and_local_symbols() {
    let input = br##"<svg width="1in" height="48px">
      <defs><symbol id="star" viewBox="0 0 30 30"><polygon points="0,0 25,25 0,25"/></symbol></defs>
      <use href="#star" width="30" height="30" x="10" y="10" fill="red"/></svg>"##;
    let art = import_svg(input).unwrap();
    assert_eq!((art.width, art.height), (96., 48.));
    assert!(art.colors.contains(&"#FF0000".into()));
}

#[test]
fn refuses_active_or_unsupported_features_instead_of_discarding_them() {
    for bad in [
        "<script/>",
        "<foreignObject/>",
        "<image href='file:///bad.png'/>",
        "<image href='data:image/png;base64,AA=='/>",
        "<g onload='alert()'/>",
        "<animate/>",
        "<style>@import url(test.css)</style>",
        "<text>Letters</text>",
        "<path style='fill:url(http://host)'/>",
        "<g style='filter:url(#blur)'/>",
        "<use href='file:///external.svg#id'/>",
        "<use href='#missing'/>",
        "<mask/>",
        "<g id='a'/><g id='a'/>",
        "<g id='a'><use href='#a'/></g>",
        "<path d='M0 0L2 4X'/><path fill='red'/>",
        "<g transform='scale(1e90)'/>",
    ] {
        let input = drawing(&format!("<rect width='100' height='100'/>{bad}"));
        assert!(import_svg(input.as_bytes()).is_err(), "accepted {bad}");
    }
}

#[test]
fn rejects_invalid_or_invisible_documents() {
    for bad in [
        "<!DOCTYPE svg><svg width='1' height='1'/>",
        "<?xml-stylesheet href='foo'?><svg width='1' height='1'/>",
        "<svg><circle r='5'/></svg>",
        "<svg viewBox='0 0 -5 5'/>",
        "<svg viewBox='0 0 5 5'><circle r='3' opacity='0'/></svg>",
        "<svg viewBox='0 0 5 5'><circle cx='99' cy='99' r='1'/></svg>",
        "<svg width='100%' height='100%'><circle r='5'/></svg>",
    ] {
        assert!(import_svg(bad.as_bytes()).is_err(), "accepted {bad}");
    }
    assert!(import_svg(&[255]).is_err());
    assert!(import_svg(&vec![b' '; 2 * 1024 * 1024 + 1]).is_err());
}

#[test]
fn caps_references_before_expansion() {
    let mut content = String::from("<rect id='a0' width='10' height='10'/>");
    for i in 0..18 {
        content.push_str(&format!(
            "<g id='a{}'><use href='#a{i}'/><use href='#a{i}'/></g>",
            i + 1
        ));
    }
    let err = import_svg(drawing(&content).as_bytes()).unwrap_err();
    assert!(err.to_string().contains("budget"));
}

#[test]
fn saved_vector_markup_is_not_trusted() {
    let mut art = import_svg(MOTH).unwrap();
    assert!(fragment(&art, "bad\"", &BTreeMap::new()).is_err());
    let bad_map = BTreeMap::from([("#FF1234".into(), "url(something)".into())]);
    assert!(fragment(&art, "ok", &bad_map).is_err());
    art.svg = art.svg.replace("<path ", "<path onload='event()' ");
    assert!(fragment(&art, "ok", &BTreeMap::new()).is_err());
}

#[test]
fn generated_flags_can_be_imported_as_player_art() {
    use motu_flag::{GenerationRequest, Layout, Role, generate, render};
    for seed in 0..18 {
        let request = GenerationRequest {
            country: "Orra & Nine Havens".into(),
            role: Role::ALL[seed as usize % Role::ALL.len()],
            seed,
            complexity: 100,
            ..Default::default()
        };
        let design = generate(&request).unwrap();
        let rendered = render(&design, Layout::Explorer).unwrap();
        let art = import_svg(rendered.as_str().as_bytes())
            .unwrap_or_else(|e| panic!("Failed to reimport seed {seed}: {e}"));
        assert_eq!((art.width, art.height), (1440., 800.));
    }
}

#[test]
fn imported_flag_and_emblem_survive_recipe_reload_and_second_import() {
    use motu_flag::{Design, ImportMode, Layout, import_design, render};
    let flag = import_design(FLAG, ImportMode::Flag, None, "Starfall").unwrap();
    let flag = import_design(MOTH, ImportMode::Emblem, Some(flag), "Moth").unwrap();
    let saved = serde_json::to_vec(&flag).unwrap();
    let loaded = Design::from_json(&saved).unwrap();
    let svg = render(&loaded, Layout::Explorer).unwrap();
    let replayed = import_svg(svg.as_str().as_bytes()).unwrap();
    let image = pixels(replayed.svg.as_bytes());
    let at = |x: usize, y: usize| image[(1440 * y + x) * 4 + 3];
    assert_eq!(at(0, 400), 255);
    assert_eq!(at(1199, 400), 255);
    assert_eq!(at(1200, 400), 0);
    assert_eq!(at(1439, 400), 0);
}

#[test]
fn trim_measures_visible_clipping_retains_paths_and_adds_transparent_margin() {
    let svg = drawing(
        r##"<defs><clipPath id="clip"><rect x="0" y="20" width="50" height="25"/></clipPath></defs>
        <rect x="-15" width="115" height="80" clip-path="url(#clip)" fill="#123456"/>
        <rect x="-10" y="17" width="10" height="33" fill="red"/>"##,
    );
    let art = motu_flag::import::import_svg_trimmed(svg.as_bytes(), 0.05).unwrap();
    assert!((art.width - 55.).abs() < 0.25 && (art.height - 27.5).abs() < 0.25);
    assert!(art.svg.contains("<path") && !art.svg.contains("<image"));
    let pixels = pixels(art.svg.as_bytes());
    assert_eq!(pixels[(55 * 8) * 4 + 3], 0);
    assert_eq!(pixels[(55 * 8 + 10) * 4 + 3], 255);
    fragment(&art, "trimmed", &BTreeMap::new()).unwrap();
    assert!(motu_flag::import::import_svg_trimmed(MOTH, f64::NAN).is_err());
}

#[test]
fn independent_groups_split_with_shared_defs_canvas_and_painter_order() {
    use motu_flag::import::import_svg_layers;
    let svg = drawing(
        r##"<title>Stars</title><defs><circle id="dot" r="20" cx="50" cy="50"/></defs>
        <g id="field"><rect width="100" height="100" fill="navy"/></g>
        <g id="crest" opacity=".5"><use href="#dot" fill="white"/></g>
        <g id="ornament" transform="translate(20 0)"><use href="#dot" fill="red"/></g>"##,
    );
    let layers = import_svg_layers(svg.as_bytes()).unwrap();
    assert_eq!(layers.len(), 3);
    let mut parts = String::new();
    for (n, art) in layers.iter().enumerate() {
        assert_eq!((art.width, art.height), (100., 100.));
        parts.push_str(&fragment(art, &format!("g{n}"), &BTreeMap::new()).unwrap());
    }
    // Each isolated canvas has an additional alpha clip. Its final 8-bit
    // compositing can differ by one rounding step at antialiased edges.
    let original = pixels(svg.as_bytes());
    let combined = pixels(drawing(&parts).as_bytes());
    assert_eq!(original.len(), combined.len());
    assert!(
        original
            .iter()
            .zip(combined)
            .all(|(x, y)| x.abs_diff(y) <= 1)
    );
}

#[test]
fn splitting_rejects_cross_group_dependencies_or_shared_opacity() {
    use motu_flag::import::import_svg_layers;
    let dependent = drawing("<g id='a'><circle r='40'/></g><g><use href='#a'/></g>");
    let effect = drawing("<g><circle r='10'/></g><g><circle r='12'/></g>")
        .replace("<svg ", "<svg opacity='.4' ");
    assert!(import_svg_layers(dependent.as_bytes()).is_err());
    assert!(import_svg_layers(effect.as_bytes()).is_err());
    assert!(import_svg_layers(FLAG).is_err());
}

#[test]
fn ordinary_editor_metadata_is_removed_and_local_quoted_urls_remain_visible() {
    let source = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 80 80"
        xmlns:inkscape="http://www.inkscape.org/namespaces/inkscape"
        xmlns:sodipodi="http://sodipodi.sourceforge.net/DTD/sodipodi-0.dtd">
        <sodipodi:namedview id="view"><inkscape:page width="80" height="80"/></sodipodi:namedview>
        <defs><radialGradient id="A"><stop offset="0" stop-color="white"/>
          <stop offset="1" stop-color="#bb0000"/></radialGradient></defs>
        <g inkscape:label="Badge" id="layer"><rect width="80" height="80" style="fill:url('#A')"/></g>
    </svg>"##;
    let art = import_svg(source).unwrap();
    assert!(!art.svg.contains("inkscape") && !art.svg.contains("namedview"));
    assert!(art.colors.iter().any(|c| c == "#BB0000"));
    fragment(&art, "badge", &BTreeMap::new()).unwrap();
}
