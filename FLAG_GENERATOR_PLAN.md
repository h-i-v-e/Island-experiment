# Flags for a fictional world

**Phase one is available in [Flag Studio](island-flag/README.md).** It includes the standalone Rust library, local browser designer, generator, component export, SVG importer and texture exporter. Start the editor from the repository root with `cargo run --manifest-path island-flag/Cargo.toml --locked --release --features studio --bin flag-studio`.

**Phase two covers Unity.** The remainder of this plan includes design targets and proposed game behaviour. In-game hoisting, live cloth preview, country registration, persistence and per-ship assignment are still to come. The [library guide](island-flag/README.md) describes the current features, file formats and limits.

Give the player three ways to fly a flag. **Generate** a believable design, **Design** one from parts or **Import SVG** from a drawing program. All three lead to the same preview, save, export and ship controls. The game uses the generator to give fictional countries recognisable identities that persist across voyages.

Build this as a standalone Rust library named `island-flag`, loadable as `motu_flag`. The portable artwork is a **self-contained SVG**. For the Explorer, the library also produces a **1440 × 800 PNG** ready for the existing stern flag. Save the editable design alongside it.

![Three fictional countries with national, merchant and naval flags](flag-examples/fictional-flags.svg)

[Open the fictional flag sheet](flag-examples/fictional-flags.svg). Read down a column to see how a merchantman and a warship can be recognised as countrymen. The moth in the right column comes from [this sample player drawing](flag-examples/player-moth.svg). These are hand-authored visual targets. The sample names illustrate possible identities. Generated artwork depends on the seed and style.

Period flags supply a vocabulary of crosses, bands, cantons, proportions and heraldry. Keep the [earlier construction sheet](flag-examples/ensigns.svg) for examples of how those parts fit. There is no historical lookup, date restriction, authenticity test or requirement to catalogue Europe before release.

## 1. What a captain can do

| Start | Interaction | Result |
| --- | --- | --- |
| **Generate** | Show six distinct candidates. Pick one, lock its colours, emblem or layout, then reroll the rest. Offer a simple-to-ornate control and an optional country style. | Open any candidate in the designer with every generated layer editable. |
| **Design** | Start blank, duplicate a country flag or edit a saved design. Select the outline, divide the field, place symbols, change colours and arrange the layers. | Save a named design, export its SVG, or hoist it on this vessel. Editing a copy leaves the country’s flag intact. |
| **Import SVG** | Choose a complete flag or a reusable emblem. Inspect the converted preview, choose the fit and keep or remap its colours. | Use the whole picture immediately or combine it with any generated or hand-built flag. The original file stays untouched. |

**Example voyage.** A player sees the Vesper Isles’ gold moth on a dark field, then recognises the same country by the moth on a forked naval flag. In port they duplicate that flag, swap the moth for their own SVG crest, keep the fork and roll through different colours. They compare the result at a distance, save it as *Night Watch* and hoist it. Only their ship changes. When they reload the game the flag still works, even if the drawing has moved.

## 2. Generate countries that look like they belong in the world

### Decide the identity once

Give each country a stable identifier and a small set of visual decisions. Use the world seed and country ID to choose these when the world is created. If the game already knows something about that country, accept its preferred colours, motifs and traditions as optional hints. The generator also works with only a seed. It must never require a political simulation.

| Fictional example | Identity that survives at a distance | Variations within the country |
| --- | --- | --- |
| Orra | Vermilion and gold, a rising or radiant sun | A broad sun disc for traders, a full sun with rays for the state, a gold cross for the navy |
| Nine Havens | Deep green, ivory and a stepped harbour tower | Waves on the national flag, a single broad stripe on traders, a forked fly on warships |
| Vesper Isles | Midnight blue, gold and a moon moth | A full moth on the main flag, a compact one in a merchant canton, a larger emblem on a naval fork |

Generate a **national flag first**. Derive merchant and naval variants from its resolved design. Preserve at least two strong identifiers such as the dominant colour pair and main silhouette. Let some countries fly the same national flag for all uses. Allow a royal standard, company mark or colonial badge later without making those extra roles compulsory.

### Make plausible choices before adding detail

1. **Pick a composition.** Start with weighted families such as plain field with a charge, bands, upright or offset cross, saltire, quartering, or an ensign with a canton. Choose a family first so the result has room for its emblem. A plain two-colour cross is a complete flag.
2. **Pick a palette.** Choose two or three main colours, with an optional accent for heraldry. Pair a light colour such as linen, silver or gold with a darker dye. Let different regions favour related palettes. Give the player unrestricted swatches and hex input.
3. **Choose a focal point.** Allow no emblem, one dominant figure, or a coherent group such as a crowned eagle carrying a shield. Place it at the centre, towards the hoist, at a cross intersection, inside a canton or in a clear panel. Make repeated small symbols a deliberate array. Reserve ornate arms for appropriate styles.
4. **Check the actual picture.** Clip to the outline. Fit the emblem inside its panel with clear space at tails and edges. Compare it with each colour it touches. Try an outline, a backing disc, a larger silhouette or a simpler motif if detail disappears. Examine both the colours and a greyscale thumbnail at 90 × 50 and 45 × 25. Penalise clutter, low contrast, hidden charges and thin stripes.
5. **Choose among good results.** For a first pass, produce up to 32 candidates, reject broken geometry and rank the rest for legibility and variety. Pick from several strong results to avoid always selecting the same simple flag. Tune the weights by reviewing contact sheets. If no candidate honours all locks, explain the conflict and let the player unlock a part.
6. **Compare with other flags.** Check other countries at low resolution, including a view with the fly obscured by a fold. Compare broad colour areas, division direction and silhouette. Changing the tiny jewels on a crown does not make a new country recognisable. Reserve exact and near-matching designs for related variants. Apply the same diversity check within the six suggestions.

The automatic generator follows these rules. The designer presents aesthetic issues as warnings the player may ignore. Structural errors and unsafe imports always need correction.

### Make randomness stable

- Maintain separate random streams for the field, palette, emblem, accessories and role variations. Use a fixed, versioned algorithm, stable component IDs and deterministic ordering. Rerolling the crown must leave the wings and field unchanged.
- Assign countries in stable ID order during world creation and compare against already reserved designs. Persist accepted results. When a country appears later, compare only the newcomer against those saved. Ship spawn order, camera position and a country rename must never change existing colours.
- Save the **resolved layers and actual colours**, component revisions, generator and schema versions, seed and reroll counters. Retain the required artwork with the save or in a versioned catalogue. A seed alone cannot preserve a flag after the art or selection weights change.
- Use the world identity pattern in TerraNullius’s `Assets/Scripts/Colonies/ColonyLedger.cs` for a separate flag register under `WorldSaves`. Keep country defaults, named player designs and per-vessel assignments separate. If permanent country or ship IDs are unavailable, allocate and persist them at creation. Avoid scene instance IDs and display names.

## 3. Give the player a practical designer

Use a large central canvas, a stack of layers on the left and controls for the selected layer on the right. Keep **Undo**, **Redo**, **Randomise unlocked**, **Import SVG**, **Save as**, **Export** and **Hoist** available throughout. Offer snapping to the centre, thirds, quarters and current panel, plus numeric controls for precise changes.

| Part | Controls |
| --- | --- |
| Cloth | Rectangle, square, pennant, swallowtail and multiple tails. Set width, height, tip length and cut depth. Show the hoist on the left. |
| Field | Plain, horizontal, vertical and diagonal bands, quartering, checks, lozenges or borders. Change stripe weights, count and direction. |
| Crosses | Centred, offset, diagonal, ragged, Greek, Latin and Maltese forms. Adjust arm widths, edge colours and layering. |
| Panels | Place a smaller composition inside a canton, shield, quarter or roundel. Clip its contents independently. |
| Figures | Start with eagles, lions, crowns, towers, anchors, suns, stars and crescents. Add local creatures, plants, constellations, sea serpents and player emblems to give the world its own heraldry. |
| Compound arms | Pick single or double heads, wings, body, tail, claws, held objects, breast shield and crown. Use named attachment points and compatible joins. Allow one wing or claw to differ from its partner. |

Select a part on the flag or in the stack. Drag, resize uniformly, rotate, mirror, reorder, duplicate, hide, group, lock or remove it. Paint the entire crest or just the beak, outline or shield. A linked palette change updates every matching slot. Detaching a slot changes one instance only. Show the part that prevents a requested edit, including a locked child of a group.

Provide a flat front view, a mirrored back, a dark and light background for cutouts and a preview on the ship’s existing moving cloth. Show a small distant view alongside the working canvas. Keep an uncommitted draft and the previous ship texture until **Hoist** succeeds. **Cancel** restores the previous view. A saved design can be reused on other vessels without changing ships that already fly an older revision.

### Represent the parts in SVG

Use a top-left origin, positive X towards the fly, positive Y down and width before height. Store layout as fractions of parent bounds or integer weights. Calculate shared edges once and give every motif a local `viewBox`, anchor points, recolourable slots, optional compatible attachments and a stable ID. Preserve proportions on detailed figures. Keep only referenced definitions in the finished file, prefix their IDs per instance and rewrite local references. Offer an expanded SVG for vector editors that handle shared instances poorly.

On the [earlier sheet](flag-examples/ensigns.svg), **Sea Eagle** keeps a 48-unit cross on a 540 × 300 field, adds a 66-unit gold cross beneath it and centres an eagle on a roundel. The same anchor is a small detail on its breast shield and the main emblem of The Sound Company. Either use can be replaced by the player’s own artwork.

## 4. Convert a player’s SVG

The player should be able to draw elsewhere, choose **Import SVG**, see the exact game result and hoist it without using the command line or opening Unity’s asset importer.

### Two uses for the same drawing

| Choice | Default handling | Editing afterwards |
| --- | --- | --- |
| **Whole flag** | Honour the source canvas, proportions, transparency and orientation. Fit the whole picture to the cloth, aligned at the hoist and centred vertically. | Treat it as one vector layer. Move, scale, recolour, add other layers or replace the drawing. |
| **Emblem** | Preserve the artwork and alpha. Offer a visible-bounds crop with a margin, and a toggle to keep the original canvas. Fit uniformly into the chosen panel. | Reuse it like a built-in symbol, including as a shield device, canton or repeating motif. Allow selected solid colours to map to palette slots. |

For a **3∶2** flag like [Starfall](flag-examples/player-flag.svg), proportional fit on the Explorer occupies **1200 × 800** pixels. The remaining **240 pixels at the fly** can stay transparent, making the flag visibly shorter. The player may instead choose a backing colour, move the picture or opt into a crop with a visible crop boundary. Display warnings if artwork misses the hoist, goes outside the cloth or appears empty. Never stretch or silently crop imported artwork. A square emblem placed at 60% of the Explorer’s height occupies a 480 × 480 canvas, with equal X and Y scale.

### Conversion sequence

1. The host picks a local file and reads bounded bytes. Keep the native API independent of filesystem paths. Do not display untrusted XML directly in a web view. The preview and the final texture both come from the converted artwork.
2. Parse uncompressed UTF-8 SVG with a bounded XML reader. Reject DTDs, entities declared by the document, scripts, event attributes, remote or local file references, data URLs, embedded HTML, external styles and animation. Permit only resolved fragment references in the same document. Reject duplicate IDs, reference cycles and excessive expansion before rendering. Set [usvg’s image resolvers](https://docs.rs/usvg/latest/usvg/struct.ImageHrefResolver.html) to deny both file and data loads explicitly.
3. Support paths, basic shapes, nested groups, transforms, solid fills and strokes, opacity, fill rules, local linear and radial gradients, clipping paths and local symbols or uses. Resolve supported presentation attributes and inline styles. Ignore harmless editor metadata. Detect unsupported *visible* features before a renderer can silently discard them. For the first release ask for live text to be converted to outlines, unsupported effects or masks to be expanded, and bitmap artwork to be converted to paths. Identify the affected group and a remedy.
4. Honour a finite, positive `viewBox`, including negative origins. If absent, derive the canvas from usable absolute dimensions. Resolve units and aspect-ratio rules consistently. If the file has neither a usable canvas nor dimensions, show a bounds-based suggestion for confirmation or a clear error. Preserve strokes and clips when calculating bounds.
5. Convert accepted content into an owned, sanitised vector layer. Rebuild the SVG using known elements and attributes. Namespace IDs and references, and validate the rebuilt result. Keep an importable part as a single layer by default. Where top-level groups can be separated without changing the rendering, offer **Split groups**. A drawing of an eagle does not automatically gain semantic controls for its wings or claws.
6. Preview the result against the target outline and background. For a complete drawing, show the original proportions next to the fitted preview. Let the player adjust fit, orientation and colour mapping, then save the safe vector data, chosen transform and palette mapping in the design. Never keep only a path to the source file. A reimport creates a new revision.
7. On cancellation, invalid artwork, rendering error or interrupted save, leave the last working flag intact. A saved design with an unavailable plugin can still display its cached PNG.

**Starting limits to test.** Bound input artwork to 2 MiB, XML depth to 64, elements to 20,000, expanded path commands to 200,000, recipe nesting to eight and output to 4096 pixels per axis. Limit reference expansion, intermediate pixel buffers and total work independently. Tune these limits against complex crests. Handle slow or failed inputs off the gameplay thread and drop stale previews.

## 5. Implement one Rust library for all three workflows

The standalone `island-flag/` crate follows the [island-building workspace pattern](island-building/Cargo.toml). It builds `motu_flag` as an `rlib` and a `cdylib`. The Rust core runs without terrain, Bevy, Unity or a graphics device. The local designer and CLI provide a way to author and inspect flags before game integration.

| Location within `island-flag/` | Responsibility |
| --- | --- |
| `src/shapes.rs`, `src/motifs/` | Parameterised SVG geometry, heraldic figures and interchangeable parts |
| `src/model.rs`, `src/compose.rs` | Typed layers, nested panels, transforms, paint slots, validation and standalone SVG |
| `src/generate.rs`, `src/generate/` | Country identities, palettes, variants, deterministic suggestions, shuffling and thumbnail comparison |
| `src/import.rs`, `src/import/validate.rs` | SVG feature checks, conversion, bounds, colours and diagnostics |
| `src/texture.rs` | Pixel budget, preview and PNG export |
| `src/native.rs`, `include/motu_flag.h`, `src/command.rs` | C interface, buffer lifetime and command decoding |
| `src/bin/flag.rs`, `src/bin/flag-studio.rs`, `studio/` | Batch export and interactive design |

### Data and ownership

A design contains an outline, named palette and ordered layers. Each layer can reference a built-in component, a nested composition or a sanitised player vector. Identical imported assets share one copy of the converted SVG in the saved design. See [the Harbour Guard recipe](island-flag/examples/harbour-guard.json) for a complete example with a nested roundel.

The caller owns the design. Only the compositor creates a renderable document. Load saved data with `Design::from_json` to validate embedded artwork as well as layer geometry. The [compiled Rust example](island-flag/src/lib.rs) shows how to create an ensign and export both formats.

Use [resvg, usvg and tiny-skia](https://docs.rs/resvg/latest/resvg/) to rasterise the actual SVG selected for export. Convert [premultiplied RGBA](https://docs.rs/tiny-skia/latest/tiny_skia/struct.Pixmap.html) to straight alpha once before PNG encoding. Bleed nearby cloth colours into transparent edge pixels to avoid dark mip fringes. Keep wind, folds and lighting in the game.

### Native boundary and packaging

```c
typedef struct { const uint8_t *data; size_t len; } MotuFlagBytes;
uint32_t GetMotuFlagApiVersion(void);
int32_t RunMotuFlag(MotuFlagBytes request, MotuFlagBytes payload, MotuFlagBytes *out);
void FreeMotuFlagBytes(MotuFlagBytes *out);
```

Use a short versioned JSON request for the command and options. Pass optional SVG bytes or a self-contained design bundle separately as the payload. The host owns both inputs for the duration of the call. Return a catalogue, resolved design, imported asset, SVG, PNG or a structured diagnostic in a single owned result. Copy the result and free it through the same library in a `finally` block on success and error. Check lengths and ABI version, clear freed buffers and prevent unwinding across the C boundary.

**Phase two only.** Adapt [the existing deployment script](island-building/deploy-unity.sh) to stage only `libmotu_flag.dylib` on Apple Silicon. Honour `CARGO_TARGET_DIR` and `MOTU_PLUGIN_DIR`. Check architecture, signature, ABI exports and a manifest covering the catalogue, source and binary. Test loading independently before installing into `packages/com.motu.bindings/Runtime/Plugins/macOS/`. Restart Unity after replacing the library. Leave the terrain and building libraries untouched.

The CLI exercises the same operations as the standalone designer.

```sh
flag generate --world-seed 174208 --country orra --role national --out export/orra
flag shuffle --design export/orra/flag.json --lock palette,emblem --out export/variant
flag import ship.svg --as flag --fit contain --profile explorer --out export/ship
flag import moth.svg --as emblem --out export/moth
flag export --design export/ship/flag.json --profile explorer --out export/replay
```

Export `flag.json` with its embedded vector assets, `flag.svg` at the design’s original proportions and, when requested, `flag.explorer.svg` and `flag.explorer.png`. Allow standalone SVG and component export. For a different cloth ratio, reflow procedural bands and crosses, scale detailed symbols uniformly and apply the player’s selected fit to imported layers.

## 6. Put flags on ships in TerraNullius in phase two

**Runtime path.** Add internal native declarations and a small public C# facade under `packages/com.motu.bindings/Runtime/`. TerraNullius already references that package. The player-facing designer and ship assignment code belong in the game. Store imports and revisions under the player’s save directory. A player build must work without Unity’s editor, AssetDatabase or write access to the installation.

1. Resolve the vessel’s current flag in this order — explicit player assignment, country and service variant, national flag, authored fallback. Preserve the existing White Ensign on vessels without an assignment until their country or player choice becomes available.
2. Generate or import on a worker. Debounce draft changes, render a 360 × 200 preview first and request full resolution on confirmation. Identify each result by draft revision and target ship. Ignore stale results if the player edits again, cancels or switches ships.
3. Decode validated PNG bytes on Unity’s main thread using an sRGB texture and [ImageConversion.LoadImage](https://docs.unity3d.com/6000.0/Documentation/ScriptReference/ImageConversion.LoadImage.html). Check dimensions and success. Use clamp, mipmaps and bilinear filtering. Cache by design content, target profile and revision. Reuse textures for identical flags across the fleet. Release runtime-owned textures after their last user. Generate nothing per frame.
4. Assign `ShipFlag.FlagTexture` on the instance. `Assets/Scripts/Ships/ShipFlag.cs` already sets `_BaseMap` through a per-renderer property block. Keep the shared material untouched. Preserve a previous override explicitly when cancelling. A null override restores the material default.
5. Save the chosen revision and a baked fallback with the vessel. Write the new bundle completely before replacing the assignment. If loading, assignment or saving fails, retain the previous working design. Reapply the saved revision after despawn and reload.

**Cloth and transparency.** The Explorer uses 3.6 × 2 m cloth with 375 vertices, a pinned left edge and UV (0, 1) at the upper hoist. Keep the current wind and distance controls. The shader in `Assets/Shaders/ShipSailCloth.shader` renders both faces and clips alpha in colour, depth and shadow passes. Export RGB8 for opaque flags and RGBA8 for forked flies or transparent padding. The back naturally mirrors the front, so show reversed lettering in the preview. Cutouts affect appearance. The solver still simulates the rectangular surface underneath.

**Offline file path.** An artist can import a generated PNG into `Assets/Flags/Generated/` and set **ExplorerShip → Stern Flag → Ship Flag → Flag Texture** on a variant. Preserve the existing material and test texture. Use sRGB, no power-of-two rescaling, max size at least 2048, mipmaps, clamp, bilinear filtering and anisotropy 4. For cutouts take alpha from the input and test mip coverage at 0.5. Copying the current opaque texture’s `alphaSource: 0` would lose the fork. The setup menu reassigns the original asset, so it should stay out of the change-flag workflow.

## 7. Deliver in testable stages

Stages 1–4 cover standalone work. All tests involving a live ship, C# or an installed plugin belong to phase two, along with stage 5. Stage 6 is ongoing art direction.

| Stage | Deliverable | Acceptance test |
| --- | --- | --- |
| 1. Library and drawing | Standalone crate, C header, typed recipes, layered SVG, PNG and loadable binary. | A separate process loads the library from an unrelated directory and reproduces one opaque and one forked flag. Show both on different Explorers without changing the shared material. |
| 2. Fictional countries | Country identities, stable generation, family variations, ranking and duplicate detection. | Generate a test world of 24 countries, render all three roles, inspect a contact sheet and replay it with ships spawned in reverse. A new country or renamed vessel leaves existing flags unchanged. |
| 3. Player designer | Blank canvas, parts, layer editing, colour links, locks, six suggestions, rerolls, undo, draft preview and saving. | A player builds a flag from scratch, locks its emblem, rerolls the field, undoes, saves and reopens it with editable parts. No hand-edited JSON is necessary. |
| 4. SVG import | Complete drawing and emblem import, safe conversion, fit controls, palette mapping and useful errors. | Import a 3∶2 flag and the square moth. Check 1200 × 800 and 480 × 480 placement respectively at the settings in section 4. Move the source files, reload and verify the stored designs. |
| 5. Ship integration | Runtime loading, per-vessel overrides, country defaults, caching, persistence, offline export and fallback. | In a player build, generate, design and import a flag, then hoist, cancel, replace and reload. With the plugin unavailable, previously saved PNGs still display. |
| 6. Art and balance | Expand regional palettes, creatures, heraldry and layout families based on playtests. | Review recognisability under poor light, at range and on folded cloth. Log the specific confusable pairs and adjust weights or silhouettes. |

The first playable release includes **generation, manual assembly and SVG import**. Additional art can ship in batches without changing saved flags.

### Verification before release

- **Generation** — replay at least 1,000 fixed seeds. Verify canonical recipes, deterministic SVG, unchanged locks and no exact duplicates between unrelated countries in the test world. Compare 360 × 200, 90 × 50 and 45 × 25 renders. Ask reviewers to match merchant and naval variants to a shuffled row of national flags without labels.
- **Import** — test a full player flag, a transparent emblem with a negative origin, repeated symbols, clip paths, non-square canvases, strokes, gradients, outlined lettering and a round trip of the library’s own exports. Verify predictable errors for malformed XML, external resources, unsupported visible content, empty canvases, cycles and resource limits. A failed import must leave the previous design intact.
- **Rust and native boundary** — run formatting, locked tests, Clippy, ABI checks and repeated concurrent calls through C and C#. Measure preview and full-resolution time and memory for a plain cross, ornate eagle and complex imported vector. Verify release of successful and failed results.
- **Unity** — extend `ShipFlagValidation.Run`, `SailingPresentationValidation.Run` and `AiShipDetailsValidation.Run` in a marked isolated project. Check front and back, hoist orientation, shadow and depth cutouts, no texture leakage between ships, pinned-edge stability, reactivation and fallback after reload. Inspect calm and storm captures at deck range, 50 m and 200 m. Test the actual `ShipEffects.UpdateFlags` boundary at 250 m and 250.1 m.

## Try the examples now

From the repository root, use a new output directory for each run.

```sh
cargo build --manifest-path island-flag/Cargo.toml --locked --release --features studio
island-flag/target/release/flag world --world-seed 174208 --countries 'Orra,Nine Havens,Vesper Isles' --out export/fleet
island-flag/target/release/flag import flag-examples/player-flag.svg --as flag --out export/starfall
island-flag/target/release/flag import flag-examples/player-moth.svg --as emblem --trim --out export/night-watch
island-flag/target/release/flag components --out export/components
```

Open `export/fleet/index.html` or `export/components/index.html` in a browser. Open any generated `flag.json` in Flag Studio to continue editing.
