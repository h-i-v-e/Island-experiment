//! Seeded country identities. A role is a variation of one identity, so the
//! three flags can be generated together or requested independently.
mod arrange;
mod identity;
mod score;
mod shuffle;

use crate::{Design, FlagError, Result};
use identity::Seed;
use score::Thumbnail;
use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};

pub use shuffle::shuffle;

macro_rules! choices {
    ($kind:ident, $default:ident $(, $variant:ident)*) => {
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "kebab-case")]
        pub enum $kind { #[default] $default, $($variant),* }

        impl $kind {
            pub const ALL: &'static [Self] = &[Self::$default, $(Self::$variant),*];
        }

        impl fmt::Display for $kind {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                let name = match self {
                    Self::$default => stringify!($default),
                    $(Self::$variant => stringify!($variant),)*
                };
                f.write_str(&name.to_ascii_lowercase())
            }
        }

        impl FromStr for $kind {
            type Err = FlagError;
            fn from_str(value: &str) -> Result<Self> {
                match value {
                    s if s.eq_ignore_ascii_case(stringify!($default)) => Ok(Self::$default),
                    $(s if s.eq_ignore_ascii_case(stringify!($variant)) => Ok(Self::$variant),)*
                    _ => Err(FlagError::Invalid(format!("Unknown {} '{value}'", stringify!($kind)))),
                }
            }
        }
    };
}

choices!(Role, National, Merchant, Naval);
choices!(Style, Auto, Heraldic, Maritime, Celestial, Wild);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GenerationRequest {
    #[serde(with = "crate::seed_value")]
    pub seed: u64,
    pub country: String,
    pub role: Role,
    pub style: Style,
    /// 0–19 selects geometry alone, 20–100 adds increasingly detailed charges.
    pub complexity: u8,
}

impl Default for GenerationRequest {
    fn default() -> Self {
        Self {
            seed: 0,
            country: String::new(),
            role: Role::National,
            style: Style::Auto,
            complexity: 50,
        }
    }
}

impl GenerationRequest {
    fn validate(&self) -> Result<()> {
        if self.complexity > 100 {
            return Err(FlagError::Invalid(
                "Complexity must be between 0 and 100".into(),
            ));
        }
        if self.country.len() > 240
            || self
                .country
                .chars()
                .any(|c| c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}'))
        {
            return Err(FlagError::Invalid(
                "A country name must be printable and fit in 240 UTF-8 bytes".into(),
            ));
        }
        Ok(())
    }
}

/// A request is independent of process hash keys, elapsed time and spawn order.
pub fn generate(request: &GenerationRequest) -> Result<Design> {
    request.validate()?;
    Ok(arrange::compose(request))
}

/// The first suggestion always matches the requested seed. Maximise separation
/// from all previous choices, with a preference for legibility at deck range.
pub fn suggestions(request: &GenerationRequest) -> Result<Vec<Design>> {
    request.validate()?;
    let mut candidate = request.clone();
    let mut pool = Vec::with_capacity(24);
    for index in 0..24 {
        candidate.seed = trial_seed(request.seed, index);
        let design = arrange::compose(&candidate);
        let image = Thumbnail::new(&design)?;
        pool.push((design, image));
    }
    let mut choices = Vec::with_capacity(6);
    choices.push(pool.swap_remove(0));
    while choices.len() < 6 {
        let best = pool
            .iter()
            .enumerate()
            .filter_map(|(index, (_, candidate))| {
                let difference = choices
                    .iter()
                    .map(|(_, used)| candidate.distance(used))
                    .min()?;
                (difference > 0).then_some((difference + candidate.quality, index))
            })
            .max();
        let (_, index) = best.ok_or_else(|| {
            FlagError::Invalid(
                "Could not find six distinct flags. Try another seed or style.".into(),
            )
        })?;
        choices.push(pool.swap_remove(index));
    }
    Ok(choices.into_iter().map(|(design, _)| design).collect())
}

fn trial_seed(seed: u64, index: u64) -> u64 {
    if index == 0 {
        seed
    } else {
        // Alternatives round-trip exactly through a studio JSON number.
        Seed(seed).branch("alternative").variant(index).0 >> 11
    }
}

/// Return national, merchant and naval flags per country in stable country order.
/// Reserve visible signatures, not just names or recipe IDs. A collision only
/// affects a later country and all three of its roles are rerolled together.
pub fn world(seed: u64, countries: &[String]) -> Result<Vec<Design>> {
    if countries.len() > 128 {
        return Err(FlagError::Invalid(
            "At most 128 countries can be generated at once".into(),
        ));
    }
    let mut names: Vec<_> = countries.iter().map(|value| value.trim()).collect();
    names.sort_unstable();
    if names.contains(&"") || names.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(FlagError::Invalid(
            "Country IDs must be non-empty and unique".into(),
        ));
    }
    let mut result = Vec::with_capacity(names.len() * 3);
    let mut reserved = Vec::with_capacity(names.len() * 3);
    for country in names {
        let mut request = GenerationRequest {
            country: country.into(),
            ..Default::default()
        };
        request.validate()?;
        let mut family = Vec::with_capacity(3);
        for trial in 0..32 {
            request.seed = trial_seed(seed, trial);
            family.clear();
            for &role in Role::ALL {
                request.role = role;
                let design = arrange::compose(&request);
                let image = Thumbnail::new(&design)?;
                if reserved.iter().any(|other| image.distance(other) < 24) {
                    break;
                }
                family.push((design, image));
            }
            if family.len() == 3 {
                break;
            }
        }
        if family.len() != 3 {
            return Err(FlagError::Invalid(format!(
                "Couldn't find a distinct flag family for '{country}'"
            )));
        }
        for (design, image) in family {
            result.push(design);
            reserved.push(image);
        }
    }
    Ok(result)
}
