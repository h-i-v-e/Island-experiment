use super::SailorReady;
use bevy::{camera::visibility::VisibilityRange, prelude::*};

/// Distance-based rendering or an explicit level for inspecting one sailor.
#[derive(Component, Default, Debug, Clone, Copy, Eq, PartialEq)]
pub enum SailorLod {
    /// Crossfade from the detailed model to the distant model between 17 and 19 metres.
    #[default]
    Auto,
    Near,
    Far,
}

/// The GLB bakes its four meshes into the same coordinate space, with all origins at the feet.
#[derive(Default)]
pub(super) struct LodMeshes {
    near_body: Vec<Entity>,
    near_face: Vec<Entity>,
    far_body: Vec<Entity>,
    far_face: Vec<Entity>,
}

impl LodMeshes {
    pub(super) fn add(&mut self, name: &str, entity: Entity) -> bool {
        match name {
            "Body and clothing" => &mut self.near_body,
            "Face" => &mut self.near_face,
            "Distant body" => &mut self.far_body,
            "Distant face" => &mut self.far_face,
            _ => return false,
        }
        .push(entity);
        true
    }

    pub(super) fn complete(&self) -> bool {
        !self.near_body.is_empty()
            && !self.near_face.is_empty()
            && !self.far_body.is_empty()
            && !self.far_face.is_empty()
    }

    fn apply(&self, commands: &mut Commands, mode: SailorLod) {
        let blend = 17.0..19.0;
        let groups = [
            (
                &self.near_body,
                &self.near_face,
                SailorLod::Near,
                0.0..0.0,
                blend.clone(),
            ),
            (
                &self.far_body,
                &self.far_face,
                SailorLod::Far,
                blend,
                f32::MAX..f32::MAX,
            ),
        ];
        for (body, face, level, start_margin, end_margin) in groups {
            let range = VisibilityRange {
                start_margin,
                end_margin,
                use_aabb: false,
            };
            for &part in body.iter().chain(face) {
                let mut entity = commands.entity(part);
                if mode == SailorLod::Auto {
                    entity.insert((Visibility::Inherited, range.clone()));
                } else {
                    let visibility = if mode == level {
                        Visibility::Inherited
                    } else {
                        Visibility::Hidden
                    };
                    entity.insert(visibility).remove::<VisibilityRange>();
                }
            }
        }
    }
}

type UpdatedLod = Or<(Changed<SailorLod>, Changed<SailorReady>)>;

pub(super) fn apply_lods(
    mut commands: Commands,
    sailors: Query<(&SailorLod, &SailorReady), UpdatedLod>,
) {
    for (mode, sailor) in &sailors {
        sailor.lods.apply(&mut commands, *mode);
    }
}
