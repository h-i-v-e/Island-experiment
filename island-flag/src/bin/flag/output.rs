use std::{
    fmt::Write as _,
    fs::{self, File},
    io::Write as _,
    path::{Path, PathBuf},
};

use clap::{Args, ValueEnum};
use motu_flag::{CrossKind, Design, Layer, Layout, Shape, motifs, render};

use super::{Error, Result};

#[derive(Clone, Copy, ValueEnum)]
enum Profile {
    /// Fit artwork to the ship's 9 by 5 cloth.
    Explorer,
    /// Preserve the source canvas.
    Original,
}

#[derive(Args)]
pub(super) struct Output {
    /// New or empty directory for the design bundle.
    #[arg(long, value_name = "DIR")]
    out: PathBuf,
    #[arg(long, default_value = "explorer")]
    profile: Profile,
    /// PNG width in pixels. Height follows the selected profile.
    #[arg(long, default_value_t = 1440, value_parser = clap::value_parser!(u32).range(1..=4096))]
    width: u32,
    /// Write only flag.svg at the selected profile.
    #[arg(long, conflicts_with = "width")]
    svg_only: bool,
}

impl Output {
    pub(super) fn single(&self, design: &Design) -> Result<()> {
        ensure_empty(&self.out)?;
        self.bundle(design, &self.out)?;
        println!(
            "{} · seed {} · {}",
            design.name,
            design.seed,
            self.out.display()
        );
        Ok(())
    }

    fn bundle(&self, design: &Design, dir: &Path) -> Result<()> {
        let layout = match self.profile {
            Profile::Original => Layout::Original,
            Profile::Explorer => Layout::Explorer,
        };
        let art = render(design, layout)?;
        if self.svg_only {
            return write_new(&dir.join("flag.svg"), art.as_str().as_bytes());
        }

        // Complete rendering and encoding before creating any files for this design.
        let png = art.png(self.width)?;
        let recipe = serde_json::to_vec_pretty(design)?;
        if recipe.len() > 16 * 1024 * 1024 {
            return Err(Error::Usage("Design exceeds the 16 MiB save limit".into()));
        }
        match self.profile {
            Profile::Original => {
                write_new(&dir.join("flag.svg"), art.as_str().as_bytes())?;
                write_new(&dir.join("flag.png"), &png)?;
            }
            Profile::Explorer => {
                let original = render(design, Layout::Original)?;
                write_new(&dir.join("flag.svg"), original.as_str().as_bytes())?;
                write_new(&dir.join("flag.explorer.svg"), art.as_str().as_bytes())?;
                write_new(&dir.join("flag.explorer.png"), &png)?;
            }
        }
        write_new(&dir.join("flag.json"), &recipe)
    }

    pub(super) fn batch(&self, designs: &[Design], seed: u64) -> Result<()> {
        ensure_empty(&self.out)?;
        let mut html = String::from(SHEET);
        writeln!(html, "<p>{} flags · seed {seed}</p><main>", designs.len()).unwrap();
        let base = match self.profile {
            Profile::Explorer if !self.svg_only => "flag.explorer",
            _ => "flag",
        };
        for (index, design) in designs.iter().enumerate() {
            // Country names stay out of filesystem paths and HTML attributes.
            let folder = format!("{:03}", index + 1);
            self.bundle(design, &self.out.join(&folder))?;
            let label = design
                .name
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            writeln!(
                html,
                r#"<article><a href="{folder}/{base}.svg"><img src="{folder}/{base}.svg" alt="">{folder} · {label}</a>
                <small>Seed {}</small>"#, design.seed
            ).unwrap();
            if !self.svg_only {
                writeln!(
                    html,
                    r#"<nav><a href="{folder}/flag.svg">SVG</a> · <a href="{folder}/{base}.png">PNG</a> · <a href="{folder}/flag.json" download>Recipe</a></nav>"#
                ).unwrap();
            }
            html.push_str("</article>\n");
        }
        html.push_str("</main>\n");
        let sheet = self.out.join("index.html");
        write_new(&sheet, html.as_bytes())?;
        println!(
            "{} flags · seed {seed} · {}",
            designs.len(),
            sheet.display()
        );
        Ok(())
    }
}

pub(super) fn components(dir: &Path) -> Result<()> {
    ensure_empty(dir)?;
    let mut html = SHEET.replace("Fleet flags", "Flag components");
    html.push_str("<p>Open a drawing to save the standalone SVG.</p><main>");
    let mut add = |id: &str, design: Design| -> Result<()> {
        let art = render(&design, Layout::Original)?;
        write_new(&dir.join(format!("{id}.svg")), art.as_str().as_bytes())?;
        writeln!(html, r#"<a href="{id}.svg"><img style="height:160px;object-fit:contain" src="{id}.svg" alt="">{id}</a>"#).unwrap();
        Ok(())
    };
    for &id in motifs::IDS {
        add(id, super::component(id.into(), &[], vec![])?)?;
    }
    for (id, variant) in [
        ("upright", CrossKind::Upright),
        ("offset", CrossKind::Upright),
        ("saltire", CrossKind::Saltire),
        ("burgundy", CrossKind::Burgundy),
        ("maltese", CrossKind::Maltese),
        ("greek", CrossKind::Greek),
        ("latin", CrossKind::Latin),
    ] {
        let shape = Shape::Cross {
            variant,
            offset: if id == "offset" { 0.35 } else { 0.5 },
            thickness: 0.15,
            border: 0.025,
        };
        let design = Design {
            name: format!("{id} cross"),
            layers: vec![Layer::new("cross", shape, &["#AC2E3A", "#EFB841"])],
            ..Design::default()
        };
        add(&format!("cross-{id}"), design)?;
    }
    html.push_str("</main>\n");
    write_new(&dir.join("index.html"), html.as_bytes())
}

fn ensure_empty(dir: &Path) -> Result<()> {
    if dir
        .try_exists()
        .map_err(|e| Error::File(dir.to_owned(), e))?
        && fs::read_dir(dir)
            .map_err(|e| Error::File(dir.to_owned(), e))?
            .next()
            .is_some()
    {
        return Err(Error::Usage(format!(
            "{} is not empty. Choose another output directory to keep existing work.",
            dir.display()
        )));
    }
    Ok(())
}

pub(super) fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| Error::File(parent.to_owned(), e))?;
    }
    File::create_new(path)
        .and_then(|mut file| file.write_all(bytes))
        .map_err(|e| Error::File(path.to_owned(), e))
}

const SHEET: &str = r#"<!doctype html>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Fleet flags</title>
<style>
body{background:#f5f2e9;color:#142e42;margin:5vw;font:18px Georgia,serif}
h1{font-weight:normal;font-size:2.4em;margin-bottom:0}
p{border-bottom:1px solid #ad9066;padding-bottom:1em;color:#86592b}
main{display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:2rem}
a{color:inherit;text-decoration:none;overflow-wrap:anywhere}
a:hover{text-decoration:underline}
img{width:100%;display:block;margin-bottom:.6rem}
small,nav{display:block;color:#75532d;margin-top:.4em;font:14px system-ui,sans-serif}
@media(max-width:700px){main{grid-template-columns:1fr}}
</style>
<h1>Fleet flags</h1>
"#;
