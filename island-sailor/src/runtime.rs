//! Bevy adapter for the authored sailor. Add [`SailorPlugin`] after Bevy's 3D plugins,
//! then spawn [`Sailor`] alongside an ordinary transform.

// Bevy obtains these owned query and resource guards from the system signature.
#![allow(clippy::needless_pass_by_value)]

use bevy::{
    asset::embedded_asset,
    ecs::system::SystemParam,
    gltf::{GltfMaterialName, GltfMeshName},
    mesh::morph::MorphWeights,
    prelude::*,
    world_serialization::{InstanceId, WorldInstanceReady, WorldInstanceSpawner},
};

use crate::SailorAppearance;

mod lod;
pub use lod::SailorLod;
use lod::{LodMeshes, apply_lods};

const MODEL: &str = "embedded://island_sailor/sailor.glb";
const FACE_TARGETS: [&str; 12] = [
    "Face 01", "Face 02", "Face 03", "Face 04", "Face 05", "Face 06", "Face 07", "Face 08",
    "Face 09", "Face 10", "Face 11", "Face 12",
];

/// Stable NPC identity. Changing either field updates this instance in place.
#[derive(Component, Clone, Copy, Debug, Eq, PartialEq)]
#[require(Transform, Visibility, SailorLod)]
pub struct Sailor {
    pub world_seed: u64,
    pub id: u64,
}

/// Present on the sailor once the model, its face targets and its colour controls are bound.
#[derive(Component)]
pub struct SailorReady {
    faces: [Entity; 2],
    swatches: [Swatch; 7],
    lods: LodMeshes,
}

/// Installs the embedded model and the systems that apply each sailor's appearance.
pub struct SailorPlugin;

impl Plugin for SailorPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "sailor.glb");
        app.add_observer(model_spawned)
            .add_observer(remove_model)
            .add_systems(
                Update,
                (spawn_models, bind_models, (apply_appearances, apply_lods)).chain(),
            );
    }
}

#[derive(Component)]
struct SailorModel;

#[derive(Component)]
struct PendingModel(InstanceId);

fn spawn_models(
    mut commands: Commands,
    owners: Query<Entity, Added<Sailor>>,
    assets: Res<AssetServer>,
) {
    for owner in &owners {
        let model = assets.load(GltfAssetLabel::Scene(0).from_asset(MODEL));
        commands
            .entity(owner)
            .with_child((SailorModel, WorldAssetRoot(model), Visibility::Hidden));
    }
}

fn remove_model(
    removal: On<Remove, Sailor>,
    mut commands: Commands,
    children: Query<&Children>,
    models: Query<(), With<SailorModel>>,
) {
    if let Ok(children) = children.get(removal.entity) {
        for child in children {
            if models.contains(*child) {
                commands.entity(*child).try_despawn();
            }
        }
    }
    commands.entity(removal.entity).try_remove::<SailorReady>();
}

fn model_spawned(
    event: On<WorldInstanceReady>,
    mut commands: Commands,
    models: Query<&ChildOf, With<SailorModel>>,
) {
    if let Ok(owner) = models.get(event.entity) {
        commands.entity(owner.parent()).remove::<SailorReady>();
        commands
            .entity(event.entity)
            .insert((PendingModel(event.instance_id), Visibility::Hidden));
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Surface {
    Coat,
    Trim,
    Cuffs,
    Iris,
    LimbalRing,
    Hair,
    Brows,
}

impl Surface {
    const ALL: [Self; 7] = [
        Self::Coat,
        Self::Trim,
        Self::Cuffs,
        Self::Iris,
        Self::LimbalRing,
        Self::Hair,
        Self::Brows,
    ];

    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "Coat" => Self::Coat,
            "Coat trim" => Self::Trim,
            "Coat cuffs" => Self::Cuffs,
            "Iris" => Self::Iris,
            "Limbal ring" => Self::LimbalRing,
            "Hair" => Self::Hair,
            "Brows" => Self::Brows,
            _ => return None,
        })
    }

    fn dye(self, look: &SailorAppearance) -> (Self, [u8; 3]) {
        match self {
            Self::Coat | Self::Trim | Self::Cuffs => (Self::Coat, look.coat),
            Self::Iris | Self::LimbalRing => (Self::Iris, look.eyes),
            Self::Hair | Self::Brows => (Self::Hair, look.hair),
        }
    }
}

struct Swatch {
    authored: LinearRgba,
    material: Handle<StandardMaterial>,
}

#[derive(SystemParam)]
struct ModelAssets<'w> {
    server: Res<'w, AssetServer>,
    meshes: Res<'w, Assets<Mesh>>,
    materials: ResMut<'w, Assets<StandardMaterial>>,
}

fn bind_models(
    mut commands: Commands,
    pending: Query<(Entity, &ChildOf, &WorldAssetRoot, &PendingModel)>,
    mut assets: ModelAssets,
    instances: Res<WorldInstanceSpawner>,
    morphs: Query<(&Name, &MorphWeights)>,
    primitives: Query<(
        &GltfMeshName,
        &GltfMaterialName,
        &MeshMaterial3d<StandardMaterial>,
    )>,
) {
    for (model, parent, scene, pending) in &pending {
        if !assets.server.is_loaded_with_dependencies(scene.0.id()) {
            continue;
        }
        let mut faces = [None; 2];
        let mut lods = LodMeshes::default();
        let mut known_meshes = true;
        let mut parts = Vec::new();
        let mut sources: [Option<StandardMaterial>; 7] = Default::default();
        for entity in instances.iter_instance_entities(pending.0) {
            if let Ok((name, weights)) = morphs.get(entity)
                && weights.weights().len() == FACE_TARGETS.len()
                && let Some(mesh) = weights
                    .first_mesh()
                    .and_then(|handle| assets.meshes.get(handle))
                && mesh
                    .morph_target_names()
                    .is_some_and(|names| names == FACE_TARGETS)
            {
                match name.as_str() {
                    "Face" => faces[0] = Some(entity),
                    "Distant face" => faces[1] = Some(entity),
                    _ => {}
                }
            }
            if let Ok((mesh_name, name, material)) = primitives.get(entity) {
                known_meshes &= lods.add(&mesh_name.0, entity);
                if let Some(surface) = Surface::named(&name.0) {
                    let source = &mut sources[surface as usize];
                    if source.is_none() {
                        *source = assets.materials.get(material.id()).cloned();
                    }
                    parts.push((entity, surface));
                }
            }
        }

        commands.entity(model).remove::<PendingModel>();
        let [Some(near_face), Some(far_face)] = faces else {
            error!("Embedded sailor is missing the twelve named targets on one of its two faces");
            continue;
        };
        if !known_meshes || !lods.complete() || sources.iter().any(Option::is_none) {
            error!("Embedded sailor requires four named meshes and all seven colour materials");
            continue;
        }
        // The seven dyeable materials belong to this NPC. Every mesh and fixed material
        // remains shared, and further appearance changes reuse these handles.
        let swatches = sources.map(|material| {
            let material = material.expect("all seven authored materials were found");
            Swatch {
                authored: material.base_color.to_linear(),
                material: assets.materials.add(material),
            }
        });
        for (entity, surface) in parts {
            let material = swatches[surface as usize].material.clone();
            commands.entity(entity).insert(MeshMaterial3d(material));
        }
        // Keep both tiers hidden until the primitive ranges and appearance can be
        // installed in the same update, including when an instance is reloaded.
        commands.entity(model).insert(Visibility::Inherited);
        commands.entity(parent.parent()).insert(SailorReady {
            faces: [near_face, far_face],
            swatches,
            lods,
        });
    }
}

type UpdatedSailor = Or<(Changed<Sailor>, Changed<SailorReady>)>;

fn apply_appearances(
    sailors: Query<(&Sailor, &SailorReady), UpdatedSailor>,
    mut morphs: Query<&mut MorphWeights>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    for (sailor, ready) in &sailors {
        let look = SailorAppearance::generate(sailor.world_seed, sailor.id);
        for &face in &ready.faces {
            if let Ok(mut weights) = morphs.get_mut(face) {
                weights.weights_mut().copy_from_slice(&look.face_weights);
            }
        }
        for surface in Surface::ALL {
            let swatch = &ready.swatches[surface as usize];
            let (anchor, [r, g, b]) = surface.dye(&look);
            let selected = Color::srgb_u8(r, g, b).to_linear();
            let base = ready.swatches[anchor as usize].authored;
            if let Some(mut material) = materials.get_mut(&swatch.material) {
                material.base_color = recolour(selected, base, swatch.authored);
            }
        }
    }
}

fn recolour(selected: LinearRgba, base: LinearRgba, shade: LinearRgba) -> Color {
    // Match the Blender colour controls. Retain each trim's distance toward black
    // or white relative to the main swatch, computed in linear light.
    fn channel(selected: f32, base: f32, shade: f32) -> f32 {
        if shade < base {
            selected * (shade / base)
        } else if shade > base {
            selected + (1.0 - selected) * ((shade - base) / (1.0 - base))
        } else {
            selected
        }
    }
    Color::linear_rgba(
        channel(selected.red, base.red, shade.red),
        channel(selected.green, base.green, shade.green),
        channel(selected.blue, base.blue, shade.blue),
        shade.alpha,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::asset::AssetId;

    fn spawn_bound(world: &mut World, id: u64) -> Entity {
        let faces = std::array::from_fn(|_| {
            world
                .spawn(MorphWeights::new(vec![0.0; 12], None).unwrap())
                .id()
        });
        let mut materials = world.resource_mut::<Assets<StandardMaterial>>();
        let swatches = std::array::from_fn(|_| Swatch {
            authored: LinearRgba::WHITE,
            material: materials.add(StandardMaterial::default()),
        });
        world
            .spawn((
                Sailor {
                    world_seed: 1984,
                    id,
                },
                SailorReady {
                    faces,
                    swatches,
                    lods: LodMeshes::default(),
                },
            ))
            .id()
    }

    #[derive(Debug, PartialEq)]
    struct AppearanceSnapshot {
        handles: [AssetId<StandardMaterial>; 7],
        colours: [Color; 7],
        weights: [Vec<f32>; 2],
    }

    fn read(world: &World, owner: Entity) -> AppearanceSnapshot {
        let ready = world.get::<SailorReady>(owner).unwrap();
        let handles = ready.swatches.each_ref().map(|swatch| swatch.material.id());
        let materials = world.resource::<Assets<StandardMaterial>>();
        AppearanceSnapshot {
            handles,
            colours: handles.map(|id| materials.get(id).unwrap().base_color),
            weights: ready
                .faces
                .map(|face| world.get::<MorphWeights>(face).unwrap().weights().to_vec()),
        }
    }

    #[test]
    fn reroll_updates_one_sailor_in_place() {
        let mut app = App::new();
        app.init_resource::<Assets<StandardMaterial>>()
            .add_systems(Update, apply_appearances);
        let first = spawn_bound(app.world_mut(), 7);
        let second = spawn_bound(app.world_mut(), 8);
        app.update();
        let first_before = read(app.world(), first);
        let second_before = read(app.world(), second);
        assert!(
            first_before
                .handles
                .iter()
                .all(|id| !second_before.handles.contains(id))
        );
        let material_count = app.world().resource::<Assets<StandardMaterial>>().len();

        for id in [9, 10, 7] {
            app.world_mut().get_mut::<Sailor>(first).unwrap().id = id;
            app.update();
            let first_after = read(app.world(), first);
            let expected = SailorAppearance::generate(1984, id);
            for weights in &first_after.weights {
                assert_eq!(weights, &expected.face_weights);
            }
            for (surface, [r, g, b]) in [
                (Surface::Coat, expected.coat),
                (Surface::Iris, expected.eyes),
                (Surface::Hair, expected.hair),
            ] {
                assert_eq!(
                    first_after.colours[surface as usize].to_linear(),
                    Color::srgb_u8(r, g, b).to_linear()
                );
            }
            assert_eq!(first_after.handles, first_before.handles);
            assert_eq!(read(app.world(), second), second_before);
            assert_eq!(
                app.world().resource::<Assets<StandardMaterial>>().len(),
                material_count
            );
        }
        assert_eq!(read(app.world(), first), first_before);
    }

    #[test]
    fn lod_uses_each_views_distance_to_the_shared_origin_and_allows_forced_review() {
        use bevy::{
            camera::{
                ShadowLodOrigin,
                primitives::Aabb,
                visibility::{
                    VisibilityRange, VisibilityRangePlugin, VisibilitySystems, VisibleEntityRanges,
                },
            },
            transform::TransformSystems,
        };

        let mut app = App::new();
        app.add_plugins((MinimalPlugins, TransformPlugin, VisibilityRangePlugin))
            .init_resource::<Assets<StandardMaterial>>()
            .configure_sets(
                PostUpdate,
                VisibilitySystems::CheckVisibility.after(TransformSystems::Propagate),
            )
            .add_systems(Update, apply_lods);

        let world = app.world_mut();
        let owner = spawn_bound(world, 3);
        let origin = Vec3::new(42.0, 3.0, -9.0);
        world
            .entity_mut(owner)
            .insert(Transform::from_translation(origin));
        let mut lods = LodMeshes::default();
        let parts = ["Body and clothing", "Face", "Distant body", "Distant face"].map(|name| {
            let part = world
                .spawn((
                    ChildOf(owner),
                    Transform::default(),
                    Visibility::Inherited,
                    Aabb::from_min_max(Vec3::splat(80.0), Vec3::splat(81.0)),
                ))
                .id();
            assert!(lods.add(name, part));
            part
        });
        assert!(lods.complete());
        world.get_mut::<SailorReady>(owner).unwrap().lods = lods;
        let [close, blend, distant] = [2.0, 18.0, 25.0].map(|z| {
            world
                .spawn((
                    Camera::default(),
                    Transform::from_translation(origin + Vec3::Z * z),
                ))
                .id()
        });
        let shadow = world
            .spawn((
                ShadowLodOrigin,
                Transform::from_translation(origin + Vec3::Z * 25.0),
            ))
            .id();

        app.update();
        let check = |world: &World, view: Entity, near: bool, far: bool| {
            let ranges = world.resource::<VisibleEntityRanges>();
            for (part, expected) in parts.into_iter().zip([near, near, far, far]) {
                assert_eq!(ranges.entity_is_in_range_of_view(part, view), expected);
            }
        };
        check(app.world(), close, true, false);
        check(app.world(), blend, true, true);
        check(app.world(), distant, false, true);
        check(app.world(), shadow, false, true);

        app.world_mut()
            .get_mut::<Transform>(owner)
            .unwrap()
            .translation += Vec3::Z * 30.0;
        app.update();
        check(app.world(), close, false, true);
        check(app.world(), distant, true, false);
        for mode in [SailorLod::Near, SailorLod::Far] {
            app.world_mut().entity_mut(owner).insert(mode);
            app.update();
            for (part, tier) in parts.into_iter().zip([
                SailorLod::Near,
                SailorLod::Near,
                SailorLod::Far,
                SailorLod::Far,
            ]) {
                let expected = if tier == mode {
                    Visibility::Inherited
                } else {
                    Visibility::Hidden
                };
                assert_eq!(app.world().get::<Visibility>(part), Some(&expected));
                assert!(app.world().get::<VisibilityRange>(part).is_none());
            }
        }
        app.world_mut().entity_mut(owner).insert(SailorLod::Auto);
        app.update();
        check(app.world(), close, false, true);
        check(app.world(), distant, true, false);
        for part in parts {
            assert_eq!(
                app.world().get::<Visibility>(part),
                Some(&Visibility::Inherited)
            );
        }
    }
}
