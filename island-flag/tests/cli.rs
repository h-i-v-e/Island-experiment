#![cfg(feature = "cli")]

use motu_flag::Design;
use std::{fs, path::PathBuf, process::Command};

struct Sandbox(PathBuf);

impl Sandbox {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("motu-flag-{name}-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn call(&self, args: &str, success: bool) -> String {
        let out = Command::new(env!("CARGO_BIN_EXE_flag"))
            .args(args.split_ascii_whitespace())
            .current_dir(&self.0)
            .output()
            .unwrap();
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert_eq!(out.status.success(), success, "{args:?}\n{stderr}");
        if success {
            String::from_utf8(out.stdout).unwrap()
        } else {
            stderr
        }
    }

    fn read(&self, file: &str) -> Vec<u8> {
        fs::read(self.0.join(file)).unwrap()
    }

    fn recipe(&self, folder: &str) -> Design {
        Design::from_json(&self.read(&format!("{folder}/flag.json"))).unwrap()
    }

    fn dimensions(&self, file: &str) -> (u32, u32) {
        let bytes = self.read(file);
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
        let w = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
        let h = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
        (w, h)
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn generated_bundle_replays_and_will_not_replace_existing_work() {
    let dir = Sandbox::new("replay");
    dir.call(
        "generate --world-seed 174208 --country orra --role national --out one",
        true,
    );
    assert_eq!(dir.dimensions("one/flag.explorer.png"), (1440, 800));

    dir.call("export --design one/flag.json --out two", true);
    for file in [
        "flag.json",
        "flag.svg",
        "flag.explorer.svg",
        "flag.explorer.png",
    ] {
        assert_eq!(
            dir.read(&format!("one/{file}")),
            dir.read(&format!("two/{file}"))
        );
    }
    let failure = dir.call("generate --seed 5 --out one", false);
    assert!(failure.contains("not empty"));
    assert_eq!(dir.read("one/flag.json"), dir.read("two/flag.json"));
}

#[test]
fn additional_locks_protect_colours_and_figure_and_report_unknown_ids() {
    let dir = Sandbox::new("locks");
    dir.call(
        "generate --seed 174208 --country orra --width 90 --out base",
        true,
    );
    dir.call(
        "shuffle --design base/flag.json --seed 42 --lock absent --out variant",
        false,
    );
    assert!(!dir.0.join("variant").exists());
    dir.call(
        "shuffle --design base/flag.json --seed 42 --lock palette,emblem --width 90 --out variant",
        true,
    );
    let original = dir.recipe("base");
    let variant = dir.recipe("variant");
    assert_eq!(original.palette, variant.palette);
    assert_eq!(variant.locked_colors.len(), variant.palette.len());
    let emblem = variant.layers.iter().find(|l| l.id == "emblem").unwrap();
    assert!(emblem.locked);
    assert_eq!(
        emblem.shape,
        original
            .layers
            .iter()
            .find(|l| l.id == "emblem")
            .unwrap()
            .shape
    );
}

#[test]
fn imports_survive_removing_the_sources_and_honour_profile_and_name() {
    let dir = Sandbox::new("import");
    let source = dir.0.join("player.svg");
    fs::write(&source, r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 3 2"><rect width="3" height="2" fill="#225588"/></svg>"##).unwrap();
    dir.call(
        "import player.svg --as flag --fit hoist --width 180 --out flag",
        true,
    );
    assert_eq!(dir.dimensions("flag/flag.explorer.png"), (180, 100));

    dir.call("component star --part points=8 --out crest.svg", true);
    dir.call("component tower --out crest.svg", false);
    dir.call("import crest.svg --as emblem --design flag/flag.json --name Zenith --profile original --width 180 --out custom", true);
    assert_eq!(dir.recipe("custom").name, "Zenith");
    assert_eq!(dir.dimensions("custom/flag.png"), (180, 120));
    fs::remove_file(source).unwrap();
    fs::remove_file(dir.0.join("crest.svg")).unwrap();
    dir.call(
        "export --design custom/flag.json --profile original --svg-only --out again",
        true,
    );
    assert_eq!(dir.read("custom/flag.svg"), dir.read("again/flag.svg"));
    assert_eq!(fs::read_dir(dir.0.join("again")).unwrap().count(), 1);
}

#[test]
fn batches_use_numbered_paths_and_escape_labels() {
    let dir = Sandbox::new("world");
    dir.call(
        "world --countries Orra,../<test> --seed 42 --svg-only --out world",
        true,
    );
    let html = String::from_utf8(dir.read("world/index.html")).unwrap();
    assert!(!html.contains("<test>"));
    assert!(html.contains("&lt;test&gt;"));
    for n in 1..=6 {
        let path = format!("{n:03}/flag.svg");
        assert!(html.contains(&path));
        assert!(dir.0.join("world").join(path).is_file());
    }
}

#[test]
fn import_fit_applies_to_every_split_layer_or_only_the_new_emblem() {
    use motu_flag::{Fit, Shape};

    let dir = Sandbox::new("placement");
    fs::write(
        dir.0.join("groups.svg"),
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="300" height="200">
        <g id="sky"><rect width="300" height="200" fill="#172546"/></g>
        <g id="sun"><circle cx="150" cy="100" r="30" fill="#FED864"/></g>
    </svg>"##,
    )
    .unwrap();
    fs::write(
        dir.0.join("sun.svg"),
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="200">
        <circle cx="100" cy="100" r="30" fill="#FED864"/>
    </svg>"##,
    )
    .unwrap();

    dir.call("import groups.svg --as emblem --split --out invalid", false);
    dir.call("import sun.svg --as flag --trim --out invalid", false);
    assert!(!dir.0.join("invalid").exists());

    dir.call(
        "import groups.svg --split --fit contain --width 90 --out split",
        true,
    );
    let split = dir.recipe("split");
    assert_eq!(split.layers.len(), 2);
    assert!(split.layers.iter().all(|l| matches!(
        l.shape,
        Shape::Vector {
            fit: Fit::Contain,
            ..
        }
    )));

    dir.call("import sun.svg --as emblem --trim --design split/flag.json --fit cover --width 90 --out crest", true);
    let appended = dir.recipe("crest");
    assert_eq!(appended.layers[..2], split.layers);
    let Shape::Vector { fit, asset, .. } = &appended.layers[2].shape else {
        panic!("expected vector layer");
    };
    assert_eq!(*fit, Fit::Cover);
    assert!(appended.assets[asset].width < 100.);
}

#[test]
fn component_sheet_contains_reusable_vector_drawings() {
    let dir = Sandbox::new("parts");
    dir.call("components --out parts", true);
    let index = String::from_utf8(dir.read("parts/index.html")).unwrap();
    let parts = fs::read_dir(dir.0.join("parts")).unwrap();
    let mut count = 0;
    for entry in parts {
        let path = entry.unwrap().path();
        if path.extension().unwrap() == "svg" {
            assert!(index.contains(path.file_name().unwrap().to_str().unwrap()));
            motu_flag::import_svg(&fs::read(path).unwrap()).unwrap();
            count += 1;
        }
    }
    assert_eq!(count, motu_flag::motifs::IDS.len() + 7);
    dir.call("components --out parts", false);
}
