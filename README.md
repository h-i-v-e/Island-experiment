# Island experiment

Procedural free-form island generation with interactive Bevy and Unity
renderers.

The [codebase rationalization and Unity package plan](CODEBASE_RATIONALIZATION_AND_UNITY_PACKAGE_PLAN.md)
governs the repository-wide review. See the [implementation report](docs/rationalization/IMPLEMENTATION.md)
for current evidence and remaining gates. For another Unity project, start with
the [runtime package installation guide](packages/com.motu.runtime/README.md).

- [`island-rs`](island-rs/) contains the Rust generator, C ABI, tests, and the
  default-enabled experimental GPU compute implementation.
- [`island-bevy`](island-bevy/) is the interactive Bevy viewer, including
  cinematic rendering, generation controls, repeatable captures, and a runtime
  CPU/GPU comparison switch.
- [`island-material-studio`](island-material-studio/) is the standalone Bevy
  procedural-material authoring application. It edits the same typed JSON
  recipes as the baker, previews them in 2D and with lit
  parallax mapping, and bakes through the shared transactional writer.
- [`island-tree`](island-tree/) owns deterministic procedural pōhutukawa,
  nīkau, harakeke, mānuka, kauri, and rimu generators, their Bevy materials and
  static-mesh compiler, and the interactive `tree-lab` editor with repeatable
  headless captures. Landscape placement policy remains in `island-bevy`.
- [`island-building`](island-building/) owns saved procedural-building recipes,
  walkable empty interiors, hinged doors, transparent close windows, three LODs,
  exterior atlas baking, and the standalone Building Studio. Planet provides the
  first terrain-placement and exploration adapter.
- [Sailor Studio](island-sailor/) previews per-NPC facial shapes and colours
  generated from a world seed and a persistent sailor ID.
- [`packages/com.motu.runtime`](packages/com.motu.runtime/) contains the reusable
  Unity runtime, editor tools, shaders, and Apple Silicon native plugin.
- [`packages/com.motu.navigation`](packages/com.motu.navigation/) is the optional
  full-LOD0 navigation extension.
- [`island-unity`](island-unity/) consumes these packages and retains the authored
  scenes, sample controls, and integration/graphics tests.

## Planet experiment

- [`planet-rs`](planet-rs/) generates spherical terrain, erosion, rivers and waterfalls.
- [`planet-bevy`](planet-bevy/) displays streamed terrain LODs, first-person exploration,
  vegetation, and detailed ocean and river effects.

Run the planet viewer from this repository root:

```sh
cargo run --locked -p planet-bevy -- --seed 42
```

The root Cargo workspace contains these two Planet crates. The Island applications
retain their independent workspaces and existing manifest-based build commands.
See the [Planet viewer guide](planet-bevy/README.md) for controls, rendering tools,
and validation commands, and the [Planet plan](planet-rs/PLANET_PLAN.md) for its geometry contract.

## Shared terrain and river finishing

Unity's shared terrain coverage follows Planet's soil-based grass response:
rich ground closes bare patches, while poorer ground retains fully bare dirt
patches with narrow blended edges. Terrain, grass shells and surface queries
use the same mask; coverage varies with the generated soil distribution.

Island river finishing grades the two full-strength dry smoothing rungs as
well as the water-contact banks. Hydraulic ownership keeps separate rivers
apart, the outer smoothing fade stays free, and final contact splitting retains
the bank constraints and frozen water clearance. Snapshot cache schema 24
regenerates islands built before this shoulder repair.

## Experimental GPU generation

The original CPU generator remains the primary runtime implementation. The
default `island-rs` Cargo feature `gpu-generation` includes GPU-native hydraulic
erosion and rock settling. Both methods use the established CPU river and
waterfall builder, preserving its connected channels and geometric waterfall
contracts. GPU-eroded terrain still differs from CPU output. CPU-only consumers
can omit the compute code with `--no-default-features`.

`island-bevy` builds both methods and exposes **CPU** and **GPU** buttons in the
header for direct A/B comparison. Unity uses the primary CPU generator only and
deploys a native plugin built without the experimental GPU feature. The choice
is also available on the Bevy command line:

```sh
cd island-bevy
cargo run --release -- --generation-method gpu --seed 666
```

CPU and GPU results use separate cache directories. See each project README for
its build, API, cache, and compatibility details.

## Procedural Material Studio

Run the standalone editor without Unity:

```sh
cargo run --release \
  --manifest-path island-material-studio/Cargo.toml -- \
  --recipe island-rs/texture-recipes/rounded-river-stones.json
```

The studio calls `island-rs` directly in process. Preview and final bake use
the same evaluator as `island-texture-baker`; parallax mapping is used only for
the lit height preview and does not alter baked height bytes.

To author buildings with these texture recipes, use [Building Studio](island-building/#palladian-buildings).

Unity and the Bevy viewer select their own linear dirt/stone colours and pass
them explicitly to the same Rust library API. The library applies those values
to embedded recipes and returns owned texture maps without writing files or
deriving a palette from the island seed itself.
