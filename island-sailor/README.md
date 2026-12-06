# Sailor Studio

Preview the barefoot sailor and generate a repeatable appearance for each NPC.
Run from the repository root.

```sh
cargo run --release --manifest-path island-sailor/Cargo.toml --features studio --bin sailor-studio -- --seed 2098 --id 1
```

Use the arrow keys to browse sailor IDs and **R** to reroll the world seed.
**1**, **2**, and **3** switch between face, full figure, and crew views.
Pass `--crew` to start with the group, or `--screenshot crew.png` to render
the selected view to a file.

Scroll out in Figure or Crew view to see the distant mesh. In Auto mode, each
sailor transitions from detailed to distant geometry between **17 and 19 m**
from the camera. The distant mesh uses 1,740 triangles across 5 primitives,
down from 9,195 triangles across 26, and keeps the same face and colours.
Press **L** to cycle through Auto, Near, and Far while holding
the camera still. For a repeatable comparison, pass `--distance 18` and
`--lod near` or `--lod far` with the same seed and ID.

On macOS, `./island-sailor/package-macos.sh` builds the double-clickable
`island-sailor/dist/Sailor Studio.app`.

## Spawn a sailor

Enable the `bevy` feature of `island-sailor` in a Bevy 0.19 app. Install
`SailorPlugin` after `DefaultPlugins`, then spawn a `Sailor` component with
the scene transform. The model is embedded in the plugin.

```rust
use bevy::prelude::*;
use island_sailor::runtime::Sailor;

fn spawn_crew(mut commands: Commands) {
    commands.spawn((Sailor { world_seed: 2098, id: 1 }, Transform::default()));
}
```

Use the NPC's saved identifier. A returning sailor keeps the same appearance
across loads and spawn orders. Changing the seed or ID on a live component
updates its face and colours. For appearance data alone, call
`motu::sailor::SailorAppearance::generate(world_seed, id)`.

Each face blends three of the twelve Blender shapes. The weights sum to one
and one shape is dominant. The coat, iris and hair each draw from a separate
seeded palette. Cuffs, coat binding, iris rims and eyebrows follow their main
colour. All sailors share the geometry and the fixed materials.

The plugin applies distance selection per camera. For a preview or render
that needs a fixed level, set the sailor's `SailorLod` component to
`SailorLod::Near` or `SailorLod::Far`. Its default is `SailorLod::Auto`.

## Update the model

For a new costume, start with the `Person • armature` hierarchy in
`person.blend`. The body keeps its editable Mirror modifier ahead of the
armature and has weights for both hands, the clavicles, the neck and the head.
In `sailor.blend`, the **Sailor clothes • conceal covered shoulders** mask on
the body hides the skin underneath the shirt and sleeves, with wrist skin
extending inside each cuff. Disable the mask when fitting a costume that
exposes those areas.

The embedded model is 1.80 m tall in its T-pose, faces +Z, and has its soles at
Y=0. Regenerate it from the authored `sailor.blend` if its geometry, face keys
or palette change.

```sh
blender -b /path/to/sailor.blend --python-exit-code 1 -P island-sailor/tools/export_sailor.py -- island-sailor/src/sailor.glb
```

For TerraNullius, regenerate the skinned character and the distant colour
palette in `Assets/Characters/StudioSailor`.

```sh
blender -b /path/to/sailor.blend --python-exit-code 1 -P island-sailor/tools/export_sailor_unity.py -- /path/to/TerraNullius/Assets/Characters/StudioSailor/Sailor.fbx
```

The export writes `SailorMaterials.json` and `SailorFarPalette.png` beside the
FBX. In Unity, run **Island → Characters → Rebuild Studio Sailor Visual** to
refresh the humanoid avatar, materials and LODs. Then run **Attach Studio
Sailor to NPC Prefab** from the same menu to update the shared crew prefab.
