use crate::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

/// The first two codes preserve the original bincode exterior flag, so loaded
/// terrain cuts still match the entrance collider saved in older snapshots.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(into = "u8")]
#[repr(u8)]
pub enum PortalProfile {
    Interior,
    LegacyExterior,
    Weathered,
}

impl From<PortalProfile> for u8 {
    fn from(value: PortalProfile) -> Self {
        value as Self
    }
}

impl<'de> Deserialize<'de> for PortalProfile {
    fn deserialize<D: serde::Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        let code = if decoder.is_human_readable() {
            #[derive(Deserialize)]
            #[serde(untagged)]
            enum Saved {
                Code(u8),
                Exterior(bool),
            }
            match Saved::deserialize(decoder)? {
                Saved::Code(code) => code,
                Saved::Exterior(flag) => u8::from(flag),
            }
        } else {
            u8::deserialize(decoder)?
        };
        match code {
            0 => Ok(Self::Interior),
            1 => Ok(Self::LegacyExterior),
            2 => Ok(Self::Weathered),
            _ => Err(serde::de::Error::custom("unknown cave portal profile")),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct MouthFlare {
    left: f32,
    right: f32,
    pub(super) height: f32,
    pub(super) lean: f32,
}

impl MouthFlare {
    fn width(self, x: f32) -> f32 {
        if x < 0.0 { self.left } else { self.right }
    }

    pub(super) fn outward(self, q: Vec2) -> Vec2 {
        Vec2::new(q.x * self.width(q.x) + q.y * self.lean, q.y * self.height)
    }

    pub(super) fn inward(self, q: Vec2) -> Vec2 {
        let y = q.y / self.height;
        let x = q.x - y * self.lean;
        Vec2::new(x / self.width(x), y)
    }
}

impl PortalProfile {
    pub(super) fn flare(self, origin: Vec3) -> MouthFlare {
        if self == Self::Weathered {
            // Sample once in island space so every mesh LOD and collision query
            // sees the same exposed shoulder, independent of triangulation.
            let grain = crate::noise::value(0x0052_494d, origin.x / 17.0, origin.y / 17.0);
            let lean = 0.18_f32.copysign(grain) + grain * 0.09;
            MouthFlare {
                left: 1.52 - lean,
                right: 1.52 + lean,
                height: 1.42,
                lean,
            }
        } else {
            MouthFlare {
                left: 1.18,
                right: 1.18,
                height: 1.30,
                lean: 0.0,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_exterior_flags_keep_the_original_collider_profile() {
        for (flag, profile) in [
            (false, PortalProfile::Interior),
            (true, PortalProfile::LegacyExterior),
        ] {
            let bytes = bincode::serialize(&flag).unwrap();
            assert_eq!(
                bincode::deserialize::<PortalProfile>(&bytes).unwrap(),
                profile
            );
            assert_eq!(
                serde_json::from_value::<PortalProfile>(flag.into()).unwrap(),
                profile
            );
            let point = Vec2::new(-2.0, 2.4);
            assert_eq!(
                profile.flare(Vec3::ZERO).outward(point),
                point * Vec2::new(1.18, 1.30)
            );
        }
    }

    #[test]
    fn weathered_shoulders_flare_unequally_and_return_to_the_throat() {
        let flare = PortalProfile::Weathered.flare(Vec3::new(999.0, 1000.0, 10.0));
        let left = flare.outward(Vec2::new(-2.0, 0.0));
        let right = flare.outward(Vec2::new(2.0, 0.0));
        assert!(left.x < -2.36 && right.x > 2.36);
        assert!((left.x + right.x).abs() > 0.3);
        for point in crate::caves::passage::section(4.0, 3.0) {
            assert!(flare.inward(flare.outward(point)).distance(point) < 1e-5);
        }
    }
}
