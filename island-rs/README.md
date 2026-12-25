# island-rs

An idiomatic Rust conversion of the Motu procedural-island project. It retains
the original free-form terrain model: random XY seed points are triangulated
with Bowyer-Watson Delaunay, and finer LODs are produced by shared-edge triangle
tessellation. It is a self-contained crate with no third-party runtime or build
service. The primary CPU implementation does not use a graphics API; the
default `gpu-generation` Cargo feature includes `wgpu` for native compute and
can be omitted from CPU-only builds.

The generator provides:

- deterministic seeded free-form terrain with configurable water coverage and elevation;
- an explicitly selected GPU generation method for hydraulic erosion and
  settled rocks, while retaining the established CPU rivers and waterfalls;
- staged perimeter-preserving XYZ smoothing between LOD refinement passes;
- graph-based thermal and hydraulic erosion over compact CSR mesh adjacency;
- persistent unconsolidated cover and noise-aligned bedrock hardness shared by
  hydraulic, thermal, and river-valley erosion;
- topology reuse across smoothing, erosion, and river passes at each LOD;
- sea-connected basin drainage shared by catchment calculation and river tracing,
  with threshold-qualified candidates covered from smaller catchments upward
  and no fixed river-count budget for islands or coastal sections;
- conforming land/relief tessellation with coarse seabed preservation;
- sink-safe drainage routing with tributary joins and per-node flow accumulation;
- river jiggle/corridor smoothing, staged LOD carving, bank incision, graded
  estuaries, tributary sediment transfer, raised alluvial valleys, and connected
  shallow-water delta fans, followed by a final carve-only river pass;
- flow-width river strips with flat reaches, gradient-adaptive waterfall
  curtains, monotonic confluences, and UVs;
- high-detail-to-coarse-LOD normal baking and directional ambient occlusion textures;
- terrain meshes at three levels of detail, normals, one-pass geometrically
  clipped grid slicing, coarser-LOD edge clamping, height maps, and per-export
  hardness/forced-rock, loose-cover, and river-bed vertex attributes;
- one XY-safe support surface shared by simulation, collision, and LOD 0
  rendering, with geometrically clipped tile slicing and LOD edge clamping;
- tree, bush, and rock placement plus packed foliage; coarse tree wood merges
  growth sections only while their net twist and endpoint-frame rotation stay
  within 45 degrees, before LOD0 tessellation and junction-aware tube projection;
- sea-depth maps and a final-terrain RG sea mask carrying coastal wave depth
  and distance from land;
- flat spatial triangle indexing, parallel RGB rendering, and a built-in PNG encoder;
- save/load of reproducible generator inputs;
- a `cdylib` exposing the principal Unity-facing C ABI allocation/release pairs,
  including owned fixed-grid mesh batches for streamed Unity terrain.

## Build and run

```sh
cargo run --release -- --seed 666 --output test.png
```

Useful options:

```text
--width <PX> --height <PX> --seed-points <16..4096>
--water-ratio <FLOAT> --max-height <FLOAT>
--hydraulic-erosion-strength <0..8>
--hydraulic-deposition-strength <0..4>
--hydraulic-deposition-slope <1..45>
--river-source-catchment-hectares <HECTARES>
--river-source-steep-catchment-multiplier <FLOAT>
--river-source-elevation-boost <FACTOR>
```

## Generation methods

### Periodic coastal sections

`Island::generate_coastal_strip(seed, options, strip_options)` generates one
square section using the shared CPU terrain pipeline. All sections use one seed
and identical terrain/seam settings; only `CoastalStripOptions.section_index`
changes. X follows the coast and repeats after `section_count` sections. Y=0 is
seaward and Y=1 is inland. The output remains flat, with normalized coordinates
covering one 2,000-metre square.

Each section has a broad indented bay between headlands and an irregular inland
mountain mass. Continental noise warps the shore and mountains; fine noise stays
active across the shallow water so detached islands can form. The cross-coast
gradient is deliberately gentler than the island falloff, including at high
water ratios. Pinned edges retain their sampled noise heights, not a constant
back-edge elevation.

For a native PNG preview:

```sh
cargo run --release --no-default-features --bin island -- \
  --terrain-shape coastal-strip --seed 42 --coastal-section-count 8 \
  --coastal-section-index 0 --water-ratio 0.6 --output coast-0.png
```

`--coastal-seam-segments` sets the initial edge partition. Each terrain refinement
doubles the join and rear-mountain segments, sampling their heights from the
original periodic noise. Finished erosion blends back to that field over 30
metres on each side of a join (and inward from the rear edge). LOD1/2 retain
this strip with an additional triangle budget, preserving interior detail. The seam blend
width and ridge height flags use normalized section units; their defaults `0.08` and
`0.02` correspond to 160 and 40 metres. Set the ridge height to zero to omit the
additional drainage divide. Independently processed section interiors share
the same final dense seam geometry at every render LOD; rivers remain
inside their section rather than crossing a join. The coastal generator is
CPU-only and rejects explicit GPU generation.

### Working harbours

The timber pier meets a 40 × 22 m stone quay at deck height. The quay's
landward edge is the public pier start and road target. The survey still
uses the natural shore for berth and channel calculations. Fit the quay
and dredge the channel in the same staged terrain edit so a failed sounding
can reject a site without changing the coast. The vegetation clearance
includes the graded slopes. The smaller paved footprint governs road access.

The pier report describes the warehouse floor centre, lighthouse base and
the direction from the lighthouse door back along the wall. Positions use
island-local metres with Z up. The arm away from the berth widens at the
entrance. Detached walls have a footbridge from the apron. Both walkways
are included in the pier navigation mesh.

Run the five-world survey with
`cargo test --manifest-path island-rs/Cargo.toml --offline --release --lib real_starting_harbours -- --ignored --nocapture`.
Set `MOTU_HARBOUR_SURVEY_DIR` to an existing scratch directory to reuse
the ungraded coastlines between runs.

### Circular islands

`Island::generate` and `Island::generate_with_forest` always use the primary CPU
implementation. Normal builds include the GPU code, but applications still
select it explicitly when they want the experimental path:

```toml
island-rs = { path = "../island-rs" }
```

```rust
use motu::{GenerationMethod, Island, IslandOptions};

let island = Island::generate_with_method(
    666,
    IslandOptions::default(),
    GenerationMethod::Gpu,
)
.expect("GPU generation failed");
```

Use `--no-default-features` for a CPU-only build without the `wgpu`, `pollster`,
or `bytemuck` dependencies.

The GPU implementation accelerates particle erosion and spatial rock settling,
targeting a similar natural character rather than identical terrain. After
erosion it deliberately uses the established CPU drainage, channel carving,
river-mesh and waterfall pipeline. GPU adapter or execution failures are
returned through the existing generation `Result`.

Generated islands retain their method. Version 18 saves persist that method so
loading regenerates through the same implementation; older saves load as CPU.
A CPU-only build returns an error when asked to load a GPU save. The Unity C ABI
keeps its historical CPU entry points and also exposes a method-aware entry
point for Unity's serialized CPU/GPU selector. Both viewers include the feature
in normal builds.

The Unity viewer constrains water ratio to `0.60..0.95`, river-source catchment
to `0.01..10` hectares, the steep-slope multiplier to `1..8`, and the
elevation boost to `0..20`.

## Terrain stones and boulders

The generator measures the sloping surface area of faces at least 45° steep,
with all vertices more than 2 m above sea level and the centre inside the
decoration boundary. Each 2.8 m² of eligible island cliff or 7.2 m² of eligible
coastal strip contributes one small rock drop, rounded over the whole terrain.
These rates were calibrated separately against the numbers that settled on
38 islands and 55 coastal sections, including polar coasts.

The simulation allows up to 114,688 ordinary drops and adds one large boulder
for every 32 ordinary drops, up to 3,584. Seeded noise clusters each population
along the cliffs. Both roll downhill together. Only rocks supported by suitable
terrain outside caves survive export. Riverbed stones are generated separately.

## Engine-neutral procedural textures

The `island-texture-baker` binary generates deterministic albedo, height,
normal, occlusion and optional packed-mask maps from the current JSON recipes
in `texture-recipes/`. Rust owns the recipe shape and evaluator; Unity and
other engines can edit the same document without reimplementing noise or
material logic. The root `material` and `albedo` blocks define the base pass,
while the ordered `layers` stack routes each scalar source independently to
height and/or albedo through remapping, masks and output bindings. A layer can
mask itself from the accumulated physical height immediately before that layer,
using editable bottom/top heights and optional inversion; this lets a colour-only
layer select low gaps in a generated stone field without creating a feedback loop.

Bake a committed recipe from the repository root:

```sh
cargo run --release \
  --manifest-path island-rs/Cargo.toml \
  --bin island-texture-baker -- \
  --recipe island-rs/texture-recipes/cracked-stone.json \
  --output artifacts/Textures/CrackedStone \
  --profile motu_unity_terrain \
  --normal-convention direct-x
```

The recipe remains engine-neutral: callers select `open-gl` or `direct-x` at
generation time, and the output manifest records the requested convention.

The editor protocol uses the same executable for machine-readable schema,
validation and resolution-limited previews. Preview output belongs under a
temporary directory such as `Library/ProceduralMaterialPreview/`; only an
explicit bake writes under Unity's `Assets/Generated/Textures`.

Hydraulic erosion strength is a multiplier over the generator's staged erosion
profile. The default is `1`; use `0` to disable hydraulic erosion while keeping
thermal erosion and river carving enabled. Through 45 degrees material retreats
along the live mesh surface normal. Above 45 degrees the movement direction
blends smoothly toward vertical lowering, becoming almost entirely downward as
the surface approaches 90 degrees; this prevents resistant cliff ridges being
drawn into extremely thin horizontal flanges. The erosion amount still uses
`sin(2θ)`, calculated from the vertical and horizontal components of the surface
normal: zero on level ground, maximum at 45 degrees, and smoothly back to zero
at vertical. Overhanging faces also receive no hydraulic retreat. Every inward
movement is limited relative to local edge length and incident projected
triangle area to prevent near-vertical faces collapsing into spikes. Each
hydraulic stage caches its starting signed XY face areas and their live values.
Every lateral erosion move is capped analytically against only the moved
vertex's incident faces, preserving their stage-start orientation and at least
20 percent of their original projected area without per-move allocation.

Hydraulic bedrock resistance uses the same continental/detail noise field as
the initial terrain. That material identity is sampled once on the base mesh
and propagated through adaptive tessellation, so coherent hard ridges survive
while soft basins retreat more quickly. Deposited, thermal, delta, and
alluvial material shares a persistent unconsolidated-cover account and is
removed at the full soft-material rate before the underlying bedrock. Hydraulic
deposition tracks the sediment actually removed from the terrain. Its strength
controls how quickly excess sediment settles, while the slope angle controls
where deposition fades to zero. The defaults deposit fully below 4 degrees,
taper smoothly to zero at 12 degrees, and retain sediment on steeper slopes
until the flow reaches gentler ground.

LOD 0 exports the corrected support surface directly, retaining hydraulic
erosion, adaptive terrain tessellation, rivers, and waterfalls
without a duplicate display mesh. Tile boundaries facing a coarser LOD still
morph back only on the requested side.

Hydraulic erosion uses the sequential path model because each path needs to
observe the terrain mutations made by earlier paths to form coherent drainage
and ridges. The bounded mesh-flow experiment is retained only for investigation
and can be selected with `MOTU_EXPERIMENTAL_MESH_FLOW=1`.

Terrain exports include explicit support-anchored UVs. `CreateSupportMesh`
provides an unambiguous XY-safe collider surface. `CreateMesh` and
`CreateMeshGrid` now export that same surface for LOD 0. Before final LOD
correction, LOD 1 and LOD 2 are each tessellated once more. Their pre-existing
shared vertices retain the exact final LOD 0 positions, while each inserted
edge midpoint samples its elevation from the final LOD 0 surface. This reduces
each adjacent density step without duplicating LOD 0 geometry. Each sliced
terrain export also owns a
parallel `material` array sampled from the final LOD 0 material field after
clipping: ordinary terrain uses X for normalized bedrock hardness and Y for
normalized loose cover. Z is the river-bed mask. W is a cached sea-proximity
strength computed over LOD 0 mesh edges before final river tracing and carving:
connected-sea vertices are one through the first two world metres, then fade
linearly to zero at twenty world metres. Sharp-terrain vertices force X to one
and Y to zero; river-bed vertices retain their material hardness and cover so
the two surface classes remain independently blendable. Sampling after slicing
keeps the attributes paired with reordered and newly inserted boundary
vertices.
All terrain and support exports are also clipped against a horizontal plane
twenty metres below sea level, matching the Explorer's anchor reach. The
near-shore wave mask keeps its independent ten-metre range. Faces crossing
the plane receive shared interpolated boundary vertices, while deeper faces
and now-unused vertices are discarded. The authoritative full terrain remains
available for height maps, sea-depth masks, river processing, and deterministic
saves.

`CreateTerrainColliderHeightMap` samples the authoritative final LOD 0 surface
on one global lattice for Unity collision. It accepts 33, 65, or 129 samples
per logical LOD 1 tile and returns respectively 2049, 4097, or 8193 samples per
world edge. Adjacent Unity tiles therefore copy their boundary rows and columns
from identical source indices. The owned export must be released with
`ReleaseTerrainColliderHeightMap`; sampling is row-parallel while output order
remains deterministic. This collision representation is a heightfield, so it
cannot reproduce overhangs, vertical faces, or multiple elevations at one XY
coordinate.

River-source selection uses one absolute catchment area for every routing pass.
Projected control areas are converted to square metres and accumulated
downstream alongside the existing vertex flow, so progressively denser meshes
measure the same physical drainage area without separate LOD controls. The
drainage graph preserves natural downhill channels and connects trapped basins
through their lowest sea-connected spill saddles. Accumulation follows graph
order across those saddles, rather than stopping at local depressions. River
tracing follows that same graph using a spill-height hydraulic reference without
excavating the downstream landscape to a low basin's floor. Channel beds retain
their per-node grade, terraces retain the local natural height budget, and
sea-level handoffs start at the actual coastline. Coastal seam exclusions remain
protected. Qualifying candidates are processed in decreasing catchment order.
Each priority trace extends to its strongest selected headwater before claiming
the whole main stem; smaller tributaries then join that established channel.
Connector spans remain covered even when they are not themselves source candidates.
There is no fixed source-count cap. Raise the catchment threshold to reduce
branch density and channel-building work. Earlier-stage anchors cannot bypass
the current threshold.

The local required area rises smoothly with the selected downhill edge's steepness;
the default multiplier is four near a vertical edge. Lower catchment areas
select more sources, while higher values produce fewer. The default is `0.05`
hectares (500 square metres) at the configured maximum elevation. There is no
hard minimum source elevation. Instead, the elevation boost raises the required
catchment continuously toward sea level. Its default of nine makes the
sea-level requirement ten times the high-elevation requirement, suppressing
short coastal rivers while retaining mountain sources.
River excavation consumes loose cover
before hardness-weighted bedrock, transfers area-weighted sediment volumes
through tributaries, records alluvial/delta/shelf raises as loose cover, and
exports the unused balance from the final carve-only outlets.

Rivers use the finishing fixes developed in Planet-experiment, adapted to
Island's horizontal XY plane and Z-up terrain. Waterfall placement follows the
incoming channel tangent, with one lateral span for crest and foot and a
sloping 2.5-metre shaping run. Existing channel and waterfall tessellation stays
local. The upstream weighted height smoothing is followed by twelve height-only
Jacobi passes over the whole river and its bank apron. The existing two-ring
apron keeps full smoothing strength, followed by two extra dry rings with
smoothstep falloff into untouched terrain. Hydraulic levels and submerged
outlets stay fixed. After shaping and coastline refinement, both the
original bank outline and newly exposed wet contacts are walked upstream;
lower upstream bank vertices are raised until all retained edges agree. The
inclination blend is then frozen and its actual clipped bank contacts are
inserted into the shared terrain with conforming edge splits. A final lift-only
walk grades these visible contacts upstream without recalculating the blend.
Waterfall bank ordering uses one flow axis across both sides of the drop,
independently of the animation UVs, which retain their full 3D flow distance.

The final terrain normal's dot product with Z-up controls water height across
the entire river: a vertical face uses 3 cm clearance, a flat reach uses its
hydraulic level, and smoothstep blends between them. Dry banks remain on the
terrain. Shared edge intersections clip water against the supporting terrain
triangles and sea plane, retaining continuous UVs. Sea-level terminal channels
keep their carved cross-section through lifting and smoothing, and additional
submerged carving updates the sea-wave suppression field.
Final bank burial interpolates the refined supporting faces in double precision.
Sea clipping welds coincident contacts and removes collapsed faces while keeping
valid thin contact triangles, so numerical seams do not become artificial banks.

Accepted waterfall patches retain one authoritative foot record during final
river placement. `CreateWaterfallFeet` exports each foot's position, downstream
direction, half-width, and vertical drop without rescanning the finished water
mesh or relying on a sharpness threshold. Consumers can therefore place spray
and mist at the same geometric foot used to construct the waterfall, while the
width and drop provide stable effect scaling. The returned vector is owned by
its opaque handle and must be released exactly once with
`ReleaseWaterfallFeet`.

The default `--seed-points 1024` matches the original generator. Staged uniform,
land-only, and relief-selective passes produce roughly 500,000 irregular
vertices for a typical finest LOD while leaving underwater regions coarser.
Raster grids are created only as derived height, normal, foliage, sea-depth, or
PNG outputs; they do not define terrain connectivity.

After all erosion, river carving and terrain repairs, the seabed is lowered by
`IslandOptions::seabed_depth_distance_ratio` times the same horizontal graph
distance from land used by the sea mask. The default is `0.1`: an additional
10 m of depth at 100 m from land. Set it to zero to disable. Land vertices are
unchanged; maps with no land keep their finite existing bed. LODs and terrain
queries are built from the deepened surface. Unity exposes this as **Seabed Depth
Distance Ratio** under generation settings; regenerate to apply. Snapshot caches
include the ratio and are invalidated for this generation change.

Initial loose soil is controlled by `IslandOptions::initial_soil_depth_metres`
(or CLI `--initial-soil-depth-metres`). It defaults to zero and must be finite and
non-negative. A positive value makes the top N metres of land loose soil before
erosion, without changing the initial surface height or coating the seabed.
Erosion removes this loose cover before bedrock. Native snapshot format version 4
includes the setting; older cached snapshots must be regenerated.

Waterfalls use the established smoothed-gradient response to choose fall size
and reach spacing, with width-dependent support clearance. The fixed 10-metre
reach and 1-metre fall experiment is removed. Each accepted terrace returns to
its local natural height, and unfinished source and shore approaches retain
their grade. Relocation stays inside the original neighbouring terrace; it
cannot combine a whole cascade into one source-side drop. Unsupported faces
retain their local grade and the connected river.
Touching channel footprints now join through safe terrain edges before profiles
are built. Larger catchments establish the receiving channel first. Each
tributary uses the receiver's final terrace height at the join. If its approach
is steep, the generator walks upstream to find a supported waterfall with room
for a level landing. Short or obstructed approaches spread the drop over the
available channel while preserving the previous cascade. A higher established
channel can capture a lower touching reach downhill. Contacts cannot cross a
dry ridge or create a cycle.
After each contact pass, catchment and configured widths are recalculated from
the redirected drainage graph. Accepted junctions remain fixed during this solve,
so resolution finishes without a source-count or iteration cap.
Unity snapshot cache schema 32 and Island Bevy cache format 23 retire earlier
river profiles. Restart an open Unity editor/player after installing the rebuilt
native plugin, then regenerate cached islands.

Rivers and lakes share their final shoreline with the terrain. After bank
smoothing and outlet grading, the water clipper records each crossing on a
terrain edge. The generator splits both adjacent faces there without moving
the original vertices. Riverbed weight stays at 100% under the water and on
the shoreline, then blends to zero at the next dry vertices. The wider carved
channel still guides vegetation placement. Regenerate existing terrain to
pick up the new edges and material weights.

Procedural trees use up to 45 degrees of twist per growth step, with no total
trunk rotation cap. Intermediate rings are retained wherever merging would exceed
45 degrees. Trunk branches are permitted on either side of a lean when their
upward-biased growth direction is safe, avoiding one-sided crowns without
increasing the branch count. These rules are shared by Planet, Island forests
and the `CreateProceduralTree` Unity export. Unity snapshot cache schema 23
retires previously generated forest meshes and overlapping waterfall supports.
After deploying the native plugin, restart an already open Unity editor or
player to load it.

Build the dynamic library with `cargo build --release`. The result is named
`motu` (`libmotu.dylib`, `libmotu.so`, or `motu.dll`, depending on platform).

## Validation

```sh
cargo fmt --check
cargo test
cargo clippy --all-targets --all-features -- -D warnings
```

The original checkout does not currently provide a reproducible comparison
build: its checked-in C++ includes a missing `erosian_map.h`, and its root
CMake file does not add the `island/main.cpp` executable. This port therefore
preserves the product capabilities and C boundary shape rather than promising
byte-identical meshes or images from the legacy implementation.

`CreateNormalMap3DC` remains a compatibility stub returning null, matching the
disabled implementation in the C++ source. Tree-billboard batching retains the
old eight-octant C allocation/release shape and is also available through the
safe Rust mesh/decoration APIs.

### Island horizon LOD3

`Island::horizon_mesh()` simplifies the complete LOD2 mesh to approximately a
quarter of its triangles and applies the same twenty-metre seabed cutoff.
`CreateIslandLod3Mesh` exports the result as one position-only mesh; release it
with `ReleaseMesh`. Generation and snapshot layouts retain LOD0-2 unchanged;
Unity prepares LOD3 once per installation on its background preparation worker.
The Unity runtime displays it beyond 2 km from the island centre with a flat,
unlit horizon-colour shader.
