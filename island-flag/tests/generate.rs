use motu_flag::{
    Clip, Design, GenerationRequest, Layer, Layout, Outline, Role, Shape, Style, generate, render,
    shuffle, suggestions, world,
};
use std::collections::BTreeSet;

fn sample(seed: u64) -> GenerationRequest {
    GenerationRequest {
        seed,
        country: "Vesper Isles".into(),
        ..Default::default()
    }
}

fn pixels(design: &Design) -> Vec<u8> {
    render(design, Layout::Explorer)
        .unwrap()
        .pixmap(90, 50)
        .unwrap()
        .take()
}

fn emblem(design: &Design) -> Option<&str> {
    design.layers.iter().find_map(|layer| match &layer.shape {
        Shape::Motif { motif, .. } if layer.id == "emblem" => Some(motif.as_str()),
        _ => None,
    })
}

#[test]
fn replay_thousand_seeds_and_render_every_generated_svg() {
    for seed in 0..1000 {
        let request = GenerationRequest {
            style: Style::ALL[seed % Style::ALL.len()],
            role: Role::ALL[seed % Role::ALL.len()],
            complexity: (seed % 101) as u8,
            ..sample(seed as u64)
        };
        let design = generate(&request).unwrap();
        assert_eq!(design, generate(&request).unwrap());
        let svg = render(&design, Layout::Original).unwrap();
        let saved: Design = serde_json::from_slice(&serde_json::to_vec(&design).unwrap()).unwrap();
        assert_eq!(
            svg.as_str(),
            render(&saved, Layout::Original).unwrap().as_str()
        );
        let image = svg.pixmap(45, 25).unwrap();
        let mut opaque = image.pixels().iter().filter(|pixel| pixel.alpha() == 255);
        let first = opaque.next().unwrap();
        assert!(opaque.any(|color| color != first), "blank flag for {seed}");
    }
}

#[test]
fn six_suggestions_preserve_seed_and_are_visibly_distinct() {
    for role in Role::ALL {
        for complexity in [0, 50, 100] {
            let request = GenerationRequest {
                role: *role,
                complexity,
                ..sample(11)
            };
            let choices = suggestions(&request).unwrap();
            assert_eq!(choices.len(), 6);
            assert_eq!(choices[0], generate(&request).unwrap());
            let images: BTreeSet<_> = choices.iter().map(pixels).collect();
            assert_eq!(images.len(), 6);
        }
    }
}

#[test]
fn world_families_keep_their_identity_regardless_of_spawn_order() {
    let mut names: Vec<_> = (0..24)
        .map(|index| format!("Republic {index:02}"))
        .collect();
    let flags = world(174208, &names).unwrap();
    names.reverse();
    assert_eq!(flags, world(174208, &names).unwrap());
    assert_eq!(flags.len(), 72);
    let images: BTreeSet<_> = flags.iter().map(pixels).collect();
    assert_eq!(images.len(), flags.len());
    for family in flags.chunks_exact(3) {
        assert_ne!(family[2].outline, Outline::Rectangle);
        for (flag, role) in family.iter().zip(Role::ALL) {
            assert_eq!(flag.role, role.to_string());
            assert_eq!(flag.country, family[0].country);
            assert_eq!(flag.palette, family[0].palette);
            assert_eq!(emblem(flag), emblem(&family[0]));
            let request = GenerationRequest {
                seed: flag.seed,
                country: flag.country.clone(),
                role: *role,
                ..Default::default()
            };
            assert_eq!(*flag, generate(&request).unwrap());
        }
    }
}

#[test]
fn randomisation_respects_locked_descendants_and_shared_colours() {
    let mut leaf = Layer::new("locked-child", Shape::motif("rose"), &["light"]);
    leaf.locked = true;
    let mut design = generate(&sample(25)).unwrap();
    design.layers.push(Layer::new(
        "nested",
        Shape::Group {
            clip: Clip::Circle,
            layers: vec![
                leaf,
                Layer::new("sibling", Shape::motif("star"), &["accent"]),
            ],
        },
        &[],
    ));
    design.locked_colors.push("ground".into());
    let other = shuffle(&design, 17).unwrap();
    assert_eq!(other, shuffle(&design, 17).unwrap());
    assert_eq!(other.palette["light"], design.palette["light"]);
    assert_eq!(other.palette["ground"], design.palette["ground"]);
    fn children(design: &Design) -> &[Layer] {
        match &design.layers.last().unwrap().shape {
            Shape::Group { layers, .. } => layers,
            _ => unreachable!(),
        }
    }
    assert_eq!(&children(&other)[0], &children(&design)[0]);
    assert_ne!(&children(&other)[1], &children(&design)[1]);
    for layer in &mut design.layers {
        layer.locked = true;
    }
    assert!(shuffle(&design, 39).is_err());
}

#[test]
fn malformed_requests_and_ambiguous_country_ids_are_rejected() {
    let mut invalid = sample(1);
    invalid.complexity = 101;
    assert!(generate(&invalid).is_err());
    assert!(world(194, &["Salt".into(), " Salt ".into()]).is_err());
    assert!(world(194, &["".into()]).is_err());
    assert!(
        generate(&GenerationRequest {
            country: "bad\nname".into(),
            ..Default::default()
        })
        .is_err()
    );
}

#[test]
fn full_seed_requests_roundtrip_through_studio_json() {
    let request: GenerationRequest = serde_json::from_str("{}").unwrap();
    assert_eq!(request, GenerationRequest::default());
    let full = sample(u64::MAX);
    let json = serde_json::to_string(&full).unwrap();
    assert!(json.contains("\"18446744073709551615\""));
    assert_eq!(full, serde_json::from_str(&json).unwrap());
}

#[test]
fn an_automatically_named_country_replays_with_its_displayed_name() {
    let mut request = GenerationRequest::default();
    let design = generate(&request).unwrap();
    request.country.clone_from(&design.country);
    assert_eq!(generate(&request).unwrap(), design);
}

#[test]
fn locked_emblem_and_palette_leave_room_to_vary_the_field() {
    let mut design = generate(&sample(2)).unwrap();
    design.locked_colors = design.palette.keys().cloned().collect();
    let mut emblem = Layer::new("emblem", Shape::motif("anchor"), &["light", "accent"])
        .placed(0.5, 0.5, 0.4, 0.72);
    emblem.locked = true;
    design.layers = vec![Layer::new("field", Shape::Field, &["ground"]), emblem];
    let changed = shuffle(&design, 111).unwrap();
    assert_eq!(changed.layers[1], design.layers[1]);
    assert_eq!(changed.palette, design.palette);
    assert_ne!(pixels(&changed), pixels(&design));
}
