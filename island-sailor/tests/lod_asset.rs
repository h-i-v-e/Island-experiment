use gltf::{Gltf, mesh::Mode};

#[derive(Default)]
struct Geometry {
    triangles: usize,
    primitives: usize,
    height: Option<(f32, f32)>,
}

#[test]
fn distance_mesh_is_substantially_cheaper_at_the_same_scale() {
    let model = Gltf::from_slice(include_bytes!("../src/sailor.glb")).unwrap();
    let mut near = Geometry::default();
    let mut far = Geometry::default();
    for node in model.default_scene().unwrap().nodes() {
        let Some(mesh) = node.mesh() else { continue };
        let tier = match node.name().unwrap() {
            "Body and clothing" | "Face" => &mut near,
            "Distant body" | "Distant face" => &mut far,
            other => panic!("Unexpected sailor node {other}"),
        };
        for primitive in mesh.primitives() {
            assert_eq!(primitive.mode(), Mode::Triangles);
            tier.triangles += primitive.indices().unwrap().count() / 3;
            tier.primitives += 1;
            let bounds = primitive.bounding_box();
            let (bottom, top) = tier
                .height
                .get_or_insert((f32::INFINITY, f32::NEG_INFINITY));
            *bottom = bottom.min(bounds.min[1]);
            *top = top.max(bounds.max[1]);
        }
    }
    assert!(far.triangles > 0 && far.triangles * 5 < near.triangles);
    assert!(far.primitives * 2 < near.primitives);
    let (near_floor, near_cap) = near.height.unwrap();
    let (far_floor, far_cap) = far.height.unwrap();
    assert!((far_floor - near_floor).abs() < 0.015);
    assert!((far_cap - near_cap).abs() < 0.025);
}
