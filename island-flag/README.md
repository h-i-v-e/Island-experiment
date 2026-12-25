# Flag Studio

Generate a fictional country's national, merchant and naval flags. Build one from layers, or bring in your own SVG. The editor, command line and native library all use the same Rust compositor. You can do everything here offline. Connecting the result to a particular vessel is reserved for the Unity phase.

## Start designing

**On a Mac with the unpacked release**, double-click **Open-Flag-Studio.command**. A Terminal window starts the local editor and opens your browser. Leave Terminal open while editing. Save your work before pressing Control-C in that window. Open `examples/fleet/index.html` to browse three families or `components/index.html` for the individual SVGs.

**From the repository root**, run the following with a Rust toolchain supporting the 2024 edition.

```sh
cargo run --manifest-path island-flag/Cargo.toml --locked --release --features studio --bin flag-studio
```

The executable embeds its own interface and binds only to `127.0.0.1` on a free port with a new session URL. Use `-- --no-open` after the Cargo command to print the address without launching a browser. The service accepts file contents selected in the browser and exposes no filesystem routes. There is no autosave. Downloads go to the browser's usual destination.

1. Enter a country, role and style, then choose one of six designs. Leave the country blank for an invented name. **New set** rolls another seed. Choosing a suggestion sets its seed, so switching roles puts the related version first. Detail below 20 produces geometric designs.
2. Choose **New** for a plain field, or **Open** for an editable JSON file. Try [Harbour Guard](examples/harbour-guard.json). Use **Add layer** for stripes, checks, crosses, discs, panels and 19 emblems. Select the double eagle to change its crown, wings, shield and the objects in its claws.
3. Drag a layer on the cloth or enter percentages in the inspector. Hold Alt to bypass snapping. Duplicate, reorder or group layers in the stack. A group clips its contents to a rectangle, circle, diamond or shield. Apply a named colour to link layers, or enter a custom hex value for one paint.
4. Lock the layers and colours to keep, then use **Shuffle unlocked**. A locked layer also protects any shared palette colours it uses during a shuffle. Undo and redo work across edits, imports and suggestion choices.
5. Compare **Original** with **Ship fit**. Inspect the reverse, the cutout against light or dark backgrounds and the two distant views. The hoist is the left edge.
6. **Save** downloads your editable JSON, including converted artwork. **Export** offers the original SVG, a 9∶5 ship SVG or a 1440 × 800 sRGB PNG. Keep the JSON to retain the individual parts, colour links and locks.

## Bring in a drawing

Choose **Import SVG**, select the file and check the ship preview before applying.

| Import mode | What happens |
| --- | --- |
| Whole flag | Uses the drawing's proportions for the original flag. The default ship fit aligns it to the left and centres it vertically. A 3∶2 source fills 1200 × 800 pixels and leaves 240 transparent pixels at the fly. Choose centred fit or explicitly crop to fill. A coloured field beneath the drawing fills any gaps. |
| Add as an emblem | Adds a vector layer to the current design. Optional trimming leaves a 5% margin on each side of the visible artwork. Move, repeat, mirror or link the original colours to palette slots. |

A whole drawing normally stays together. To edit sections separately, prepare 2–16 independent top-level groups and select **Split top-level groups into layers**. Shared root opacity or clipping and references from one group to another require a single layer. A drawn eagle keeps its vector shapes. The individual wing and claw controls belong to built-in eagles.

Use uncompressed UTF-8 SVG up to 2 MiB with a positive viewBox or absolute dimensions. Basic geometry, paths, groups, transformations, fills and strokes, opacity, inline presentation styles, local uses, linear and radial gradients and clip paths are supported. Outline text, convert bitmaps to paths, inline stylesheets and expand patterns, masks and filters first. Scripts, event handlers, animation, external files and data URLs are rejected. Only the converted artwork is previewed and saved. A failed conversion leaves the draft intact.

## Command line

In the unpacked package, run `./flag`. From source, run `cd island-flag`, then `cargo build --locked --release --features studio` and substitute `./target/release/flag`. The sample SVGs live in `../flag-examples/` in the repository and `examples/` in the package.

```sh
./flag generate --world-seed 174208 --country Orra --role national --out export/orra
./flag suggestions --country Orra --style maritime --complexity 80 --out export/choices
./flag world --world-seed 174208 --countries 'Orra,Nine Havens,Vesper Isles' --out export/fleet
./flag shuffle --design export/orra/flag.json --lock emblem --seed 42 --out export/variant
./flag import examples/player-flag.svg --as flag --fit hoist --out export/starfall
./flag import examples/player-moth.svg --as emblem --trim --design export/orra/flag.json --out export/custom
./flag export --design examples/harbour-guard.json --profile original --svg-only --out export/guard
./flag component double-eagle --part wings=raised --part left-claw=sword --out export/eagle.svg
./flag components --out export/parts
./flag catalogue
```

Use a new or empty directory for each bundle. Existing files are protected. Omit a generation seed to roll a fresh one. The styles are `auto`, `heraldic`, `maritime`, `celestial` and `wild`. The `world` command sorts up to 128 unique country names, compares small renders to avoid lookalikes and writes national, merchant and naval designs in order for each name. If a collision requires a new seed, the whole family changes together. Persist the resolved JSON to retain a country's exact appearance when changing the roster or updating the generator.

| Output | Contents |
| --- | --- |
| `flag.json` | Self-contained schema 1 design, including embedded vector assets and the resolved seed |
| `flag.svg` | Standalone vector at original proportions in the default bundle |
| `flag.explorer.svg` | Vector laid out for 9∶5 cloth |
| `flag.explorer.png` | 1440 × 800 by default, RGB8 when opaque and straight RGBA8 for transparent areas and cutouts |
| `index.html` | Local visual index for suggestions, world generation or component export |

Use `--profile original` for the original SVG and a matching `flag.png`. With `--svg-only`, only `flag.svg` is written for each design, at the selected profile. Use `--width` for another PNG size. Neither dimension exceeds 4096. Complex nested artwork may need a smaller width. The PNG contains the flat artwork with no simulated folds or lighting.

## Rust and dynamic loading

This crate has its own workspace and lockfile. A Rust consumer can use `motu_flag = { package = "island-flag", path = "../island-flag", default-features = false }`. See the compiled example in `src/lib.rs`. Build just the library with `cargo build --locked --release --lib --no-default-features` in this directory. The Rust API and C ABI share the same implementation. The studio and CLI link the Rust library directly.

Load `libmotu_flag.dylib` on macOS, check `GetMotuFlagApiVersion() == 1` and use [motu_flag.h](include/motu_flag.h). Pass a UTF-8 JSON command and optional payload to `RunMotuFlag`. The buffer lengths are byte counts. Inputs remain owned by the caller. Copy the output and call `FreeMotuFlagBytes` on the same descriptor even for errors, before unloading. A nonzero status indicates failure. A valid output descriptor then contains a JSON error message. The C loader in `tests/native_smoke.c` demonstrates the complete lifetime.

| Command JSON | Payload | Returned bytes |
| --- | --- | --- |
| `{"op":"catalogue"}` | Empty | JSON with motifs, part options, roles and styles |
| `{"op":"generate","request":{"seed":174208,"country":"Orra","role":"naval"}}` | Empty | One resolved design |
| `{"op":"suggestions","request":{"style":"wild","complexity":75,"seed":5}}` | Empty | Array of six designs |
| `{"op":"world","seed":5,"countries":["Orra","Vesper"]}` | Empty | Array of six designs for two countries |
| `{"op":"import","mode":"flag","name":"Starfall"}` | Raw SVG | Design with embedded vectors. Use `"split":true` for independent groups |
| `{"op":"import","mode":"emblem","trim":true}` | Raw SVG | Emblem on a navy field. Include a `design` in the request to append to an existing flag |
| `{"op":"validate"}` or `{"op":"shuffle","seed":9}` | Design JSON | Validated or shuffled design |
| `{"op":"svg","profile":"original"}` | Design JSON | Self-contained SVG |
| `{"op":"png","profile":"explorer","width":1440}` | Design JSON | Encoded PNG |

The command and payload are each limited to 16 MiB. Use decimal strings for seeds above JavaScript's safe integer range. Layers run from back to front in saved JSON. `x` and `y` are centre positions, `w` and `h` are dimensions, all relative to the parent. Rotation is in degrees. Paints are palette names or `#RRGGBB`. Layer IDs are unique throughout the tree. A design allows 512 layers, eight nested groups, 64 embedded assets and 8 MiB of expanded artwork. Use `Design::from_json` for untrusted designs.

## Check or package from source

Run in `island-flag/`. The native test builds and loads a release library from a separate C process. The macOS packager checks the current architecture and code signatures and produces a local folder plus a ZIP. It never installs a Unity plugin.

```sh
cargo fmt --check
cargo test --locked --all-features
cargo test --locked --no-default-features
cargo clippy --locked --all-targets --all-features -- -D warnings
./scripts/test-native.sh
./scripts/package-macos.sh
```

The package defaults to `target/Flag-Studio-macOS-<architecture>`. Supply a fresh directory as the script's argument to keep multiple builds. The local build is not notarised for distribution.
