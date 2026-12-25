//! File and argument handling for the same flag operations used by the studio.
#[path = "flag/output.rs"]
mod output;

use std::{
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
    process::ExitCode,
    time::{SystemTime, UNIX_EPOCH},
};

use clap::{Args, Parser, Subcommand, ValueEnum};
use motu_flag::{
    Design, Fit, FlagError, GenerationRequest, ImportMode, ImportOptions, Layer, Layout, Role,
    Shape, Style, catalogue, generate, import_with, render, shuffle, suggestions, world,
};
use output::Output;

#[derive(Debug, thiserror::Error)]
enum Error {
    #[error(transparent)]
    Flag(#[from] FlagError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("{0}: {1}")]
    File(PathBuf, #[source] io::Error),
    #[error("{0}")]
    Usage(String),
}

type Result<T> = std::result::Result<T, Error>;

#[derive(Parser)]
#[command(
    version,
    about = "Design fantasy flags and export SVG artwork and PNG ship textures."
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Create a flag for a country. Omit the seed for fresh artwork.
    Generate(Generation),
    /// Produce six alternatives and a local contact sheet.
    Suggestions(Generation),
    /// Produce related national, merchant and naval designs per country.
    World {
        /// Comma-separated country names, e.g. "Orra,Nine Havens,Vesper".
        #[arg(long, value_delimiter = ',', required = true)]
        countries: Vec<String>,
        #[arg(long, visible_alias = "seed")]
        world_seed: Option<u64>,
        #[command(flatten)]
        output: Output,
    },
    /// Reroll a saved design while retaining existing locks.
    Shuffle {
        #[arg(long)]
        design: PathBuf,
        #[arg(long)]
        seed: Option<u64>,
        /// Additional locks, e.g. palette,emblem or individual layer IDs.
        #[arg(long, value_delimiter = ',')]
        lock: Vec<String>,
        #[command(flatten)]
        output: Output,
    },
    /// Convert local SVG artwork, or place it on a saved design.
    Import(Import),
    /// Re-render a self-contained JSON design.
    Export {
        #[arg(long)]
        design: PathBuf,
        #[command(flatten)]
        output: Output,
    },
    /// Print the available motifs, parts, styles and roles as JSON.
    Catalogue,
    /// Write all emblem and cross SVGs with a local visual index.
    Components {
        #[arg(long, value_name = "DIR")]
        out: PathBuf,
    },
    /// Export an isolated motif as a transparent, square SVG.
    Component {
        motif: String,
        /// Up to four #RRGGBB paints in silhouette, accent, highlight, detail order.
        #[arg(long, value_delimiter = ',')]
        colors: Vec<String>,
        /// Set a motif option. Repeat for additional parts.
        #[arg(long = "part", value_name = "SLOT=VALUE")]
        parts: Vec<String>,
        #[arg(long, value_name = "FILE.svg")]
        out: PathBuf,
    },
}

#[derive(Args)]
struct Generation {
    #[arg(long, visible_alias = "seed")]
    world_seed: Option<u64>,
    #[arg(long, default_value = "")]
    country: String,
    /// National, merchant or naval.
    #[arg(long, default_value_t)]
    role: Role,
    /// Auto, heraldic, maritime, celestial or wild.
    #[arg(long, default_value_t)]
    style: Style,
    /// Ornament level, from 0 to 100.
    #[arg(long, default_value_t = 50, value_parser = clap::value_parser!(u8).range(0..=100))]
    complexity: u8,
    #[command(flatten)]
    output: Output,
}

impl Generation {
    fn into_request(self) -> (GenerationRequest, Output) {
        let request = GenerationRequest {
            seed: self.world_seed.unwrap_or_else(fresh_seed),
            country: self.country,
            role: self.role,
            style: self.style,
            complexity: self.complexity,
        };
        (request, self.output)
    }
}

#[derive(Args)]
struct Import {
    file: PathBuf,
    #[arg(long = "as", default_value = "flag")]
    mode: Mode,
    /// Base design for an emblem. Defaults to a navy field.
    #[arg(long)]
    design: Option<PathBuf>,
    /// Crop an emblem to the artwork with a small margin.
    #[arg(long, conflicts_with = "split")]
    trim: bool,
    /// Separate a flag's top-level SVG groups into editable layers.
    #[arg(long)]
    split: bool,
    /// Align at the hoist, centre inside the layer, or crop to fill it.
    #[arg(long)]
    fit: Option<Placement>,
    #[arg(long)]
    name: Option<String>,
    #[command(flatten)]
    output: Output,
}

#[derive(Clone, Copy, ValueEnum)]
enum Mode {
    Flag,
    Emblem,
}

#[derive(Clone, Copy, ValueEnum)]
enum Placement {
    Hoist,
    Contain,
    Cover,
}

fn main() -> ExitCode {
    if let Err(error) = run(Cli::parse().command) {
        eprintln!("flag: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn run(command: Command) -> Result<()> {
    match command {
        Command::Generate(args) => {
            let (request, output) = args.into_request();
            output.single(&generate(&request)?)
        }
        Command::Suggestions(args) => {
            let (request, output) = args.into_request();
            output.batch(&suggestions(&request)?, request.seed)
        }
        Command::World {
            countries,
            world_seed,
            output,
        } => {
            let seed = world_seed.unwrap_or_else(fresh_seed);
            output.batch(&world(seed, &countries)?, seed)
        }
        Command::Shuffle {
            design,
            seed,
            lock,
            output,
        } => {
            let mut design = load_design(&design)?;
            apply_locks(&mut design, &lock)?;
            output.single(&shuffle(&design, seed.unwrap_or_else(fresh_seed))?)
        }
        Command::Import(args) => import(args),
        Command::Export { design, output } => output.single(&load_design(&design)?),
        Command::Catalogue => {
            println!("{}", serde_json::to_string_pretty(&catalogue())?);
            Ok(())
        }
        Command::Components { out } => output::components(&out),
        Command::Component {
            motif,
            colors,
            parts,
            out,
        } => {
            let design = component(motif, &colors, parts)?;
            let svg = render(&design, Layout::Original)?;
            output::write_new(&out, svg.as_str().as_bytes())
        }
    }
}

// New interactive rolls fit losslessly into both Rust and JavaScript numbers.
fn fresh_seed() -> u64 {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    (elapsed.as_nanos() as u64) & ((1 << 53) - 1)
}

fn read_limited(path: &Path, mib: u64) -> Result<Vec<u8>> {
    let limit = mib * 1024 * 1024;
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(limit + 1).read_to_end(&mut bytes))
        .map_err(|e| Error::File(path.to_owned(), e))?;
    if bytes.len() as u64 > limit {
        return Err(Error::Usage(format!(
            "{} exceeds {mib} MiB",
            path.display()
        )));
    }
    Ok(bytes)
}

fn load_design(path: &Path) -> Result<Design> {
    Ok(Design::from_json(&read_limited(path, 16)?)?)
}

fn import(args: Import) -> Result<()> {
    let mode = match args.mode {
        Mode::Flag if args.design.is_some() || args.trim => {
            return Err(Error::Usage(
                "--design and --trim require --as emblem".into(),
            ));
        }
        Mode::Emblem if args.split => {
            return Err(Error::Usage("--split requires --as flag".into()));
        }
        Mode::Flag => ImportMode::Flag,
        Mode::Emblem => ImportMode::Emblem,
    };
    let options = ImportOptions {
        mode,
        trim: args.trim,
        split: args.split,
    };
    let base = args.design.as_deref().map(load_design).transpose()?;
    let first = base.as_ref().map_or(0, |d| d.layers.len());
    let title = args
        .file
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Custom flag");
    let mut design = import_with(&read_limited(&args.file, 2)?, options, base, title)?;
    if let Some(name) = args.name {
        design.name = name;
    }
    if let Some(placement) = args.fit {
        for layer in &mut design.layers[first..] {
            if let Shape::Vector { fit, .. } = &mut layer.shape {
                *fit = match placement {
                    Placement::Hoist => Fit::Hoist,
                    Placement::Contain => Fit::Contain,
                    Placement::Cover => Fit::Cover,
                };
            }
        }
    }
    args.output.single(&design)
}

fn component(motif: String, colors: &[String], options: Vec<String>) -> Result<Design> {
    let mut paints = ["#182539", "#D69424", "#B12331", "#FFF3D3"];
    if colors.len() > paints.len() {
        return Err(Error::Usage("Provide at most four colours".into()));
    }
    for (slot, color) in paints.iter_mut().zip(colors) {
        *slot = color;
    }
    let mut parts = std::collections::BTreeMap::new();
    for option in options {
        let (key, value) = option
            .split_once('=')
            .ok_or_else(|| Error::Usage("Expected --part SLOT=VALUE".into()))?;
        if parts.insert(key.to_owned(), value.to_owned()).is_some() {
            return Err(Error::Usage(format!("Duplicate part {key}")));
        }
    }
    Ok(Design {
        name: format!("Motif {motif}"),
        width: 1.,
        height: 1.,
        layers: vec![Layer::new("emblem", Shape::Motif { motif, parts }, &paints)],
        ..Design::default()
    })
}

fn apply_locks(design: &mut Design, locks: &[String]) -> Result<()> {
    for lock in locks {
        if lock == "palette" {
            design.locked_colors = design.palette.keys().cloned().collect();
        } else if !lock_layers(&mut design.layers, lock) {
            return Err(Error::Usage(format!("Unknown layer ID {lock:?}")));
        }
    }
    Ok(())
}

fn lock_layers(layers: &mut [Layer], lock: &str) -> bool {
    let mut matched = false;
    for layer in layers {
        let emblem = matches!(layer.shape, Shape::Motif { .. } | Shape::Vector { .. });
        if layer.id == lock || (lock == "emblem" && emblem) {
            layer.locked = true;
            matched = true;
        } else if let Shape::Group { layers, .. } = &mut layer.shape {
            matched |= lock_layers(layers, lock);
        }
    }
    matched
}
