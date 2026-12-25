//! The native ABI and local studio share the same typed command decoder.
use crate::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub fn catalogue() -> Value {
    let motifs: Vec<_> = motifs::IDS
        .iter()
        .map(|id| {
            let options: std::collections::BTreeMap<_, _> =
                motifs::options(id).iter().copied().collect();
            json!({"id":id, "options":options})
        })
        .collect();
    json!({"schema":SCHEMA,"motifs":motifs,"styles":Style::ALL,"roles":Role::ALL})
}

const fn full_width() -> u32 {
    1440
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "kebab-case", deny_unknown_fields)]
enum Command {
    Catalogue,
    Generate {
        #[serde(default)]
        request: GenerationRequest,
    },
    Suggestions {
        #[serde(default)]
        request: GenerationRequest,
    },
    World {
        #[serde(with = "crate::seed_value")]
        seed: u64,
        countries: Vec<String>,
    },
    Import {
        mode: ImportMode,
        #[serde(default)]
        trim: bool,
        #[serde(default)]
        split: bool,
        name: Option<String>,
        svg: Option<String>,
        design: Option<Design>,
    },
    Validate {
        design: Option<Design>,
    },
    Shuffle {
        design: Option<Design>,
        #[serde(with = "crate::seed_value")]
        seed: u64,
    },
    Svg {
        design: Option<Design>,
        #[serde(default)]
        profile: Layout,
    },
    Png {
        design: Option<Design>,
        #[serde(default = "full_width")]
        width: u32,
        profile: Option<Layout>,
    },
}

fn bytes(value: &impl Serialize) -> Result<Vec<u8>> {
    Ok(serde_json::to_vec(value)?)
}

fn read_design(design: Option<Design>, payload: &[u8]) -> Result<Design> {
    match design {
        Some(d) if payload.is_empty() => Ok(d),
        None if !payload.is_empty() => Ok(serde_json::from_slice(payload)?),
        _ => Err(FlagError::Invalid(
            "Provide a design either inline or in the payload".into(),
        )),
    }
}

/// Run a JSON command. Import accepts raw SVG bytes as the payload. Other
/// design operations accept a serialized recipe instead of the inline design.
pub fn run_command(request: &[u8], payload: &[u8]) -> Result<Vec<u8>> {
    if request.len() > MAX_BUNDLE || payload.len() > MAX_BUNDLE {
        return Err(FlagError::Invalid("Command exceeds 16 MiB".into()));
    }
    let command: Command = serde_json::from_slice(request)?;
    match command {
        Command::Catalogue => bytes(&catalogue()),
        Command::Generate { request } => bytes(&generate(&request)?),
        Command::Suggestions { request } => bytes(&suggestions(&request)?),
        Command::World { seed, countries } => bytes(&world(seed, &countries)?),
        Command::Import {
            mode,
            trim,
            split,
            name,
            svg,
            design,
        } => {
            let data = match &svg {
                Some(xml) if payload.is_empty() => xml.as_bytes(),
                None if !payload.is_empty() => payload,
                _ => return Err(FlagError::Invalid("Provide SVG bytes exactly once".into())),
            };
            bytes(&import_with(
                data,
                ImportOptions { mode, trim, split },
                design,
                name.as_deref().unwrap_or("Imported flag"),
            )?)
        }
        Command::Validate { design } => {
            let design = read_design(design, payload)?;
            design.validate()?;
            bytes(&design)
        }
        Command::Shuffle { design, seed } => {
            let design = read_design(design, payload)?;
            design.validate()?;
            bytes(&shuffle(&design, seed)?)
        }
        Command::Svg { design, profile } => Ok(render(&read_design(design, payload)?, profile)?
            .into_string()
            .into_bytes()),
        Command::Png {
            design,
            width,
            profile,
        } => render(
            &read_design(design, payload)?,
            profile.unwrap_or(Layout::Explorer),
        )?
        .png(width),
    }
}
