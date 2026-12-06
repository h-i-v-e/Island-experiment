# Planet experiment

The current default is a **2000 m radius** tectonic planet. A separate dry Moon
recipe, companion Moon, star sphere and visitable Sun use the same scaled solar
system. Day/night speed remains independently adjustable.

- [Solar system, gravity-linked orbits and space-flight controls](ORBITS.md)
- [Dense radial forests, cold-climate conifers and rendering budgets](FORESTS.md)

Isolated inland seas are filled before final river excavation when the setting
is enabled. River beds newly carved below zero retain their above-sea water
profile, and existing ocean openings stay clear. The moving ocean is flattened
at actual river contact edges and blends back to waves beyond each outlet.

Deep enough depressions on qualifying river routes form lakes at their lowest
sea-connected spill. Feeders meet the lake level and water continues from the
outlet down a new reach. Lake and river surfaces share a clipped shoreline mesh.
The original lake banks are held close to the waterline and blend into the
surrounding terrain, with an opening for the channel.

Successful river sources persist through terrain refinement and final bank
finishing. Their unit-sphere directions are matched locally to the current mesh,
then retraced along valid drainage to the sea before new catchment candidates.
Inherited reaches retain their actual rainfall catchment even when refinement
puts them below the source threshold. The planet's global network stays uncapped.
The generation cache revision retires geometry built before source retention.
Final bank contacts retain their water profile's river ownership, including
thin inherited tributaries and contacts outside the direct reach lookup.

The spherical planet generator and Bevy viewer in the Island-experiment
repository. A closed spherical mesh is built from seeded random surface vertices,
using a translating plane to order an incremental
convex-hull construction of the spherical Delaunay triangulation.

See [the planet conversion plan](../planet-rs/PLANET_PLAN.md) for the geometry contract,
validation requirements, and staged conversion of the inherited code.

`planet-rs` owns spherical topology, 3D continental/detail noise, geology,
hydraulic/thermal erosion, and radial river drainage/carving. `planet-bevy`
displays the terrain, a player-centred spherical ocean, and terrain-fitted river
surface meshes. The Island applications share this repository and retain their
independent Cargo workspaces.

## Run the planet prototype

From the Island-experiment repository root:

```sh
cargo run -p planet-bevy -- --seed 42 --vertices 4096
```

The parameter panel opens on the left. Edit the draft settings and press
**Generate**; the current planet stays visible while a background worker builds
the next one. The controls show generation followed by render preparation while
LOD meshes and surface maps bake. The new planet's rendered chunks and collision
terrain activate together once rendering is ready; the old planet remains
visible and walkable until then. **New seed** advances the seed and generates. **Previous** swaps
the displayed planet and settings with the previous successful result, keeping
the camera position for comparison. Failed generation or render preparation keeps the current result.

**Quick preview** selects 1024 starting points, three refinement stages, and one
river refinement for faster experiments. **Full detail** restores 4096 starting
points, five refinements, and three river refinements. These buttons edit the
settings; press Generate to apply them. **Defaults** resets the draft settings.

The collapsible sections expose terrain/noise, hydraulic and thermal erosion,
tessellation/smoothing, river width/depth/upstream narrowing/catchment, and inland-sea filling
passes. Visibility, shading, edges, and Front/Back/River camera buttons act
immediately. **F1** hides or shows the panel (`--hide-controls` starts it hidden).
Dragging or scrolling inside the panel leaves the camera alone.

Drag outside the panel to orbit, scroll to zoom, **W** toggles triangle edges, **S** switches
flat/smooth shading, **O** toggles sea, **R** toggles rivers, **Home** resets the
camera, **B** toggles before/after channel carving, and **Esc** exits. The default terrain view is smoothly shaded.
`--view back` inspects the opposite hemisphere; `--view river` frames a channel
close-up. `--no-ocean` and `--no-rivers` expose the bed; `--uncarved` shows the
terrain before the final channel carve with the same camera.
Radius is the fixed physical sea level; the viewer uses normalized units so
camera controls work at any radius.

The default sea-level radius is **1000 metres (1 km)**. Click a point on the
planet without dragging to arrive there in first person, with your eyes 1.7 m
above the surface. The controller collides with the displayed terrain triangles;
local up always points away from the planet centre. Visible seas support movement
at the water surface; hiding the sea lets you explore the seabed.

On foot, **WASD** moves, the **mouse** looks, **Shift** runs, and **Space** jumps.
Walking speed is 4.5 m/s, running speed 9 m/s, and gravity 9.81 m/s² toward the
centre. Steep uphill cliffs block movement. **Tab** releases the mouse and pauses
the view for screenshots; repeated presses keep it released. Click the world to
resume capture. **Esc** returns to the exact
previous orbit view, where clicking another point starts a new visit. Leaving
the app releases the mouse. The parameters panel returns in orbit mode.
The radius control and `--radius` use metres and set walking scale and export
units together.

## Procedural buildings

Author buildings in the [Building Studio](../island-building/README.md), then
select a recipe when launching Planet:

```sh
cargo run -p planet-bevy -- --building-recipe island-building/recipes/cottage.json
```

Press **H** while aiming at level, dry ground to place a building. On foot, it
places ahead of the explorer. Without a recipe path, H uses the built-in hut.
Placement checks the footprint and entrance approach, fits a level foundation,
and rejects water, unsuitable height differences, and overlapping buildings.
Recipe reads, scene reads/writes, and generation run in the background. Walk
through an open entrance with the normal
controller; **E** opens or closes a nearby door from either side. Walls, fixed
glass, closed doors, floors, and ceilings participate in exploration collision.

The collapsible **Buildings** window accepts recipe and scene paths and provides
Place, Save scene, and Load scene. Scene files retain placement transforms and
door angles, and bind to the generated terrain and its physical radius. Loading
prepares all replacement buildings before changing the displayed scene; a failed
generation retains existing placements. Existing scene files must be loaded
before overwriting, and external edits produce a conflict. Material recipe paths
remain references to their source directory; use a Studio export's `recipe.json`
to place a building with portable material dependencies.

LOD0 keeps the walkable interior and transparent glass. LOD1 removes interior
render surfaces and uses opaque windows; LOD2 uses the baked exterior atlas on a
minimal 3D shell. Nearby openings and occupants keep LOD0 resident. Door state
and structural collision are independent of the active visual LOD.

Nearby rock patches refresh after 12 metres of movement. Their terrain query,
local snapshot and rock generation run on a worker sharing immutable terrain and
BVH buffers; refreshing a patch does not copy terrain on the movement thread.
Each job retains its generation until completion, while displayed rock contacts
remain local to the explorer.
The moving rock-mask coordinate frame uses one shared 48-byte GPU buffer. Patch
updates keep terrain and grass material bindings intact instead of rewriting the
coordinate frame on every material.

After initial erosion and each terrain refinement stage, a fresh river network
excavates channels without adding river tessellation, waterfalls or water meshes.
Loose soil is removed before hardness-dependent bedrock. Excavated volume flows
downstream, with up to 70% available to gentle alluvial banks and the remainder
feeding coastal fans. Channel cores stay clear of deposits; fill heights are
limited by local cell spacing to avoid sediment spikes. Material leaving the
bounded coastal fan is recorded as export to the unresolved ocean. These passes
use the existing river depth, width, taper and catchment controls. Inland-sea
filling follows each pass, before the final detailed river carve.

River finishing now ports the original Island generator's fixed downstream
profiles, five-segment gradient response, terrace spacing, and waterfall lip /
face / landing construction into radial heights and local tangent planes.
Channels are carved against that hydraulic profile before water is assembled.
Flat reaches retain a level cross-section, and confluences use the receiving
lower profile. Waterfall face support follows its own primary upstream path
and stops at the downstream merge. Other feeders and the receiving river retain
their own profiles, even when they run through the same waterfall footprint;
the face raise cannot turn those channels into a mound. Primary paths use flow
catchment, including where several river widths reach the same width cap.
Waterfall placement also reserves the receiving channel's full bank apron around
each junction. If a proposed upstream blend, face or landing overlaps that zone,
the terrace step waits for a safe position farther upstream. The lower channel
stays clear into the merge. Short branches without enough room omit the fall.
Placement also keeps the complete support rectangles of neighbouring waterfalls
separate, including crossing bank aprons and the upstream blend. Conflicting
steps wait farther upstream, leaving a 75 cm gap at the default radius. Delayed
terrace drops retain their planned height and can combine at the next clear
position, so moving a fall does not excavate the upstream river more deeply. This
prevents one waterfall's lower profile from cutting through another's bank
repair. Chunk cache generation 9 retires meshes baked before this separation.
Island's bank lift raises low bank vertices
to the water surface and blends a 4–20 metre apron into the outer terrain at
the default radius. Final boundary water vertices are pinned to the actual
terrain, including after drainage repair; there is no width cut through open
water. Vertical waterfall faces retain a three-centimetre surface clearance
at the default radius, with their dry banks pinned to the terrain.
Water binding uses slope along the river flow, so steep sideways banks do not
grow waterfall-like water sheets. The planned river level caps ordinary reaches;
terrain above it stays dry even inside a channel footprint. Actual waterfall
supports retain their clearance after bank grading.
River finishing keeps the profile and ownership fixed through up to three
width-based tessellation passes, with a two-ring terrain apron. Edge targets
are 1.5–5 metres at the default radius. A separate 1.25-metre-target pass and
one final face subdivision add detail across waterfall banks.
After lifting, four simultaneous height-relaxation passes retain the smoothstep
cross-section target and smooth the outer apron while fixing the bank and
waterfall patch. Two final tangent-plane bank passes use Island's 0.45 smoothing
strength and its width/edge movement limits. Junctions, waterfall anchors and
one neighbouring bank vertex remain fixed; unsafe triangle moves are rejected.
Terrain and water use the same outline. **B** compares radial shaping on this
final topology, using a saved pre-carve height snapshot.
Waterfalls retain the original 2.5-metre shaping run and upstream repair apron
at the default radius. A distance weight fades bank lifting over the 2.5 metres
before the lip, and six radial smoothing passes fill low gaps and clamp high
banks toward the lip. Two groups of six final smoothing passes round the whole
river corridor and bank apron, including both sides of each waterfall.
Smoothing stays at full strength through the two-ring outer apron, then fades
with a smoothstep across two more mesh rings into untouched terrain. This
uses Island's bank-ridge fix without changing the local tessellation footprint.
Ordinary banks retain their pinning floors; hydraulic ceilings and minimal lifts
of connected feeders preserve downhill paths. Submerged roots stay fixed. Sea-level channel interiors have a separate opening
mask: they remain below sea level rather than being classified as dry banks.
The last fall's submerged bed uses the channel-depth cross-section, and bank
lifting, bed relaxation, approach smoothing and final smoothing leave that bed
intact. Final grading keeps these submerged roots open; generation rejects an
outlet that has been refilled above sea level.
At placement, the fall follows the incoming river tangent. Across the drop,
its crest and foot use one straight centreline and the same width, so a bend
or a width change in the sampled reaches cannot shift the banks sideways.
Centreline distance and width blend back to the natural river through the
upstream repair area, landing and outer bank apron. Ownership still follows
the original connected reaches. The original downstream run and smooth face
profile remain intact; there is no later compression of terrain positions.
Final river water uses the same inclination blend everywhere:
`alignment = clamp(dot(terrain_normal, radial_up), 0, 1)`,
`flat = alignment * alignment * (3 - 2 * alignment)`, and
`water = lerp(terrain + 3 cm, regular_water_level, flat)` at the default radius.
Area-weighted normals come from the final smoothed terrain. Vertical surfaces
use the terrain offset, flat reaches use the regular hydraulic level, and
inclined reaches interpolate continuously without a face/foot mask switch.
The smoothstep easing settles gently into both the vertical and flat methods.
Dry boundary vertices remain clamped to terrain so the banks cannot float.
After all smoothing, each bank is walked from downstream to upstream using
distance along the connected river network. Any lower bank vertex is lifted
to the preceding height. The two sides remain independent, submerged outlets
stay open, and nearby disconnected bends do not set each other's bank heights.
A lift-only drainage pass raises any newly trapped feeding terrain; no later
incision can reopen the banks. The terrain pass checks both the original
corridor rim and the final wet outline. If lifting exposes another dry outline,
grading repeats with all previous constraints retained.

After the inclination blend, actual clipped water–terrain contact points are
inserted into the shared terrain and graded upstream as well. These conforming
edge splits preserve the surface before lifting, and both meshes then use the
same graded bank vertices. Water carries its existing bed clearance through that
final lift; the slope blend is not recalculated afterwards. This keeps the thin
waterfall face clearance while preventing a new dip between graded terrain
vertices. Straightened waterfalls use their own flow axis for bank ordering
across bends.
Use **Falls** in the view controls (or `--view waterfall`) to inspect a cascade.
Use **Mouth** (`--view mouth`) to inspect a final waterfall entering the sea.
The graded ocean mesh described below retains fine curvature at waterfall mouths.

Sea-level receiving reaches retain their natural centreline, width and zero-height
profile, even when a bend passes back through the upstream waterfall rectangle.
They cannot inherit the face lift, straightening or extra face subdivision. This
prevents a sideways water curtain or a raised support shelf from damming the sea
channel. The above-sea waterfall approach keeps its existing alignment and bank
pinning. Chunk cache generation 10 retires the old shelf geometry.

River geometry now also uses Island's animated water shading, adapted to radial up.

## Spherical ocean

The ocean's four circular swells, independently scrolling ripple normals, whitecaps,
onshore breakers, shallow-water attenuation and coloured absorption now run on
the planet. Wave phases use fixed planet positions and continuously integrated
time. Moving the player or changing wave speed does not restart or drag them.
The shader receives sun shadows, reflects the sky and sun, and uses the opaque
scene colour and depth for refraction. A bounded screen-space ray march adds
terrain reflections, with sky fallback beyond the viewport or reflection range.
This replaces Unity's flat planar reflection camera on the curved planet.

Four seeded random sources wander over the sphere at **0.35 m/s** by default,
turning gradually and transporting their heading over the curved surface. Their
walk uses fixed simulation steps so frame rate and camera movement do not alter
the paths. Each source radiates outward in true surface distance `d`, using
`h = A * sin²(π d/R) * sin(2π(d - speed*t)/wavelength + phase)` for `0 < d < R`,
and zero outside that range. Here `R` is the physical planet radius: **1 km along
the surface** on the default planet. Each contribution has zero height and slope
at both ends, with maximum amplitude halfway out. The four contributions overlap;
other sources can still contribute at a source's centre. The manual wavelengths
are 60, 30, 15 and 8 m, twice their original lengths. The default wave-height
multiplier is 2; setting **Wave height scale** to 1 restores the old amplitude.
Analytic derivatives provide matching normals.
Coastal breakers and shallow-water suppression apply after the swells combine.

Shore waves have a 24 m wavelength and use Island's asymmetric breaker profile.
They start steepening below 5 m depth and reach full shaping by 3.5 m: the
shore-facing rise compresses while the back stretches to preserve the complete
wavelength. Shaping fades outside the 96 m coastal band and on coarse geometry.
The shore wave retains its depth-capped amplitude through the ordinary swell's
shallow/distance fade, with river outlets excluded. Normals include both the
depth transition and coastal envelope gradients; breaker foam follows the crest.

Foam uses Island's improved single-texture breakup: smoothly blended, animated
cellular distortion makes rounded pockets in a 7 m repeating noise volume.
Fixed 3D coordinates keep it continuous around the globe. Ordinary whitecaps
form only in the top 20% of the **signed combined** wave crest envelope, with
strength rising linearly to full at 18 m/s wind (9 m/s in manual-wave mode).
Coastal breakers and contact rings share the same breakup. Stored trails use a
stable local wave envelope, so they survive troughs but clear in calm water and
flattened river mouths. History is mapped to the displaced world surface using
a bounded inverse solve, and follows the same animation clock as the waves.

One closed spherical mesh rotates its dense pole beneath the camera, including
when walking around the planet. Concentric rings start at **1 m spacing within
256 m**, then double spacing every eight rings up to 8 m on the default 1 km
planet. The far spacing remains bounded by curvature; neither the antipode nor
ring transitions have open seams. Geometric waves fade from 192 to 256 m;
filtered ripple normals and unresolved swell roughness remain visible farther
away. Default geometry is 410,018 vertices and 820,032 triangles. Moving the
camera changes only the entity rotation, not its vertex buffers. This ocean
mesh has its own fixed 500,000 vertex / 1,000,000 triangle limit, separate from
the terrain streaming budget.

Six **1024² cube-map faces** sample the final displayed terrain for radial depth,
geodesic distance to land and river-mouth suppression. Shore-distance propagation
crosses cube edges. Depth covers 0–10 m and land distance 0–128 m; filtering
across cube faces avoids longitude/pole seams. Waves flatten over land, shallow
seabeds and river outlets. The maps have their own checksummed `.ocean-v1` cache
beside the terrain chunks. Regeneration publishes matching terrain, collision
and coastal maps together. The initial bake runs in the background; subsequent
loads reuse the maps without invalidating existing terrain LOD caches.

The **Ocean** section changes wave amplitude, speed, source drift, choppiness, foam, roughness,
refraction, fine radius and spacing immediately. It also pauses animation,
disables geometric displacement and displays depth, land-distance or source maps.
The **Sources** view colours each source's influence, centre and 1 km boundary.
Set source drift to zero to hold the centres still while the waves keep travelling;
Pause freezes both waves and centres. Changing the planet seed chooses four new
sources without rebuilding the ocean mesh.
Grid changes rebuild only the ocean mesh asynchronously; settings exceeding its
budget report an error and retain the last good mesh. **O** still toggles the sea.
Walking uses the mean sea sphere; wave buoyancy is not implemented.

```sh
cargo run -p planet-bevy -- --view ocean
cargo run -p planet-bevy -- --view shore --ocean-paused
cargo run -p planet-bevy -- --ocean-view distance --view back
cargo run -p planet-bevy -- --ocean-view sources --ocean-paused
cargo run -p planet-bevy -- --view ocean --ocean-drift 0
python3 planet-bevy/tools/check_ocean.py # native GPU wave/cube-map regression
```

## Sea and river shader effects

The active environment effects from Unity's `SeaWater`, `RiverWater`, shared
`WaterOptics`/`OceanOptics`/`RiverSurface`, foam-history and underwater shaders
are adapted to the spherical viewer:

| Effect | Planet implementation |
| --- | --- |
| River flow | Generated metre coordinates follow the drainage network, sharing downstream phase through confluences and clipped chunk edges. Cotangent gradients orient broad/fine ripple normals through bends and vertical falls. |
| Lakes | Smooth radial normals, low roughness and full water Fresnel give standing water a glassy surface. Reflections use the main view's scene colour and depth, with the shared sky reflection as fallback. |
| Rapids and waterfalls | Slope uses the normal's alignment with radial up. Rapids roughness, stretched travelling foam and fine falling-water streaks use Unity's scales, thresholds and 9 m/s fall speed. |
| Estuaries | Flat low river surfaces blend into ocean absorption and reflection settings within 2 m of sea level. |
| Depth optics | RGB Beer–Lambert absorption, dielectric Fresnel, roughness-filtered glints and sun/shadow lighting. Distorted colour lookups reject foreground and above-water banks, bound displacement by water depth, and revalidate the final sample. |
| Independent surface detail | Animated ripple normals bend reflected rays. Refraction has a separate moving distortion bounded by water depth and physical scale. Reflected rays reject false silhouette hits and fall back to sky. |
| Ocean detail | Filtered scalar-noise gradients, two moving ripple bands, unresolved slope variance, backlit crest translucency, coastal tint and whitecap coverage. |
| Persistent foam | Two 512² GPU textures cover a 256 m local patch. Foam is reprojected across the sphere, advected by displacement changes and drift, deposited and exponentially faded with Unity's 6 s lifetime. Dry and suppressed areas clear; regeneration resets the history. |
| Water contacts | Up to 32 expanding foam/normal rings follow the displaced ocean. First-person sea footsteps and landings emit them. |
| Waterfall foot mist | At most 32 nearby LOD0 feet use animated, shadow-lit volumes with 28 depth-clipped ray-march samples, rising wisps and downstream dissipation. Placement samples the final river and terrain surfaces so the dense base clears the finished landing. One proxy mesh and unchanged active instances are reused. |
| Underwater | A per-pixel, displaced waterline applies RGB extinction and suspended-particle haze. The actual scene/surface depth stops absorption at the first exit. The underside uses water-to-air Fresnel and total internal reflection. |

Scene colour, depth and mist lookups convert between camera viewport and full
render-target coordinates, including the offset introduced by the open parameter
panel. The GPU optics probe covers both full and offset viewports.

These shader changes do not move river vertices or alter bank pinning, carving,
waterfall placement, or the four wandering wave-source profiles. River LOD1–3
retain their terrain texture fallback. Flow coordinates are derived when a river
chunk is uploaded; the additional UV bytes count toward the streaming budget.
Existing terrain LOD and coastal-map cache keys remain valid.

The **Sea & river effects** controls adjust distortion, absorption, scene
reflections, river ripples/whitewater, waterfall flow speed, persistent foam,
mist and underwater haze. Ocean Pause freezes these animations together.
Boat-specific hull volumes, deck clamps, ship wakes and hull spray have no
boat data source in Planet and remain outside this environment port. Weather
cloud shadows are likewise supplied only when a weather system exists; current
water uses the viewer's sun shadows and radial daylight.

```sh
cargo run -p planet-bevy -- --view waterfall --ocean-paused
cargo run -p planet-bevy -- --view shore --water-reflections 1
cargo run -p planet-bevy -- --view underwater
cargo run -p planet-bevy -- --view underwater --no-underwater # optical comparison
```

Offscreen captures now wait for GPU pipeline compilation and fail on shader
errors. For local shader iteration only, `PLANET_LIVE_WATER_SHADERS=1` reloads
the repository's shader sources during a capture. Ordinary packaged viewers
continue to use their embedded sources.

## Forests

Forests reuse Unity Island's procedural tree generator through the local `motu`
library. Four shared prototypes supply branched wood, detailed foliage, eight
nearby leaf shells, and a coarse distant trunk and canopy. Bark and foliage use
procedural surface detail, radial wind, sun shadows, cloud shadows and the final
depth buffer.
Growth steps rotate by at most 45 degrees, with no trunk-wide rotation budget.
Intermediate rings are omitted only while net twist and endpoint-frame rotation
stay within 45 degrees; otherwise a support ring is retained before
tessellation and smoothing. The final rounding pass supports those short spans.
Trunk-side branch eligibility uses the resulting upward-biased growth direction,
so a slight trunk lean does not exclude branches on half the trunk. Branch count
and tessellation levels stay unchanged.

Seeded equal-area candidates keep density independent of terrain tessellation.
Roots are fitted to the displayed terrain, with radial up and clearance around
river beds, beaches, steep ground and the snowline. A seamless globe mask from
the accepted roots supplies forest-floor shading and removes grass below trees.
Placement and prototype generation run on a worker retaining the current terrain
generation and sharing its immutable query index when available. Meshes are
shared by instances; coarse uploads and nearby spawns have per-frame limits.

Trees select their LOD by camera distance in both orbit and first-person views.
Fine wood is used within 30 m, leaf shells nearby, and detailed foliage out to
240 m by default. Beyond the detailed range, trees use the simplified canopy
and Island's single straight, four-sided LOD2 trunk (8 vertices, 12 triangles).
Both parts share one mesh and draw, with separate foliage/bark shading, so far
trees stay attached to the ground without increasing draw calls.
Each coarse canopy stays visible until its detailed replacement is ready, then
hands back when the tree leaves the range. Meshes remain shared between trees,
and coarse forest cells beyond the planet's curvature are hidden conservatively.

Use **Forest** or **Inspect forest** to visit a lit grove. The **Forests** section
controls visibility and the detailed-tree range. Forest assets and roots are
replaced when the planet is regenerated. For command-line comparisons:

```sh
cargo run -p planet-bevy -- --view forest
cargo run -p planet-bevy -- --view forest --forest-distance 0 # inspect coarse trunks/canopies
cargo run -p planet-bevy -- --no-forests
```

### Upstream bank grading

The final uphill-only pass covers both the water contact and the two full-strength
bank smoothing rungs behind it, bounded by the carved footprint. It follows
separate contour rungs on each bank while the outer smoothing fade joins the
natural valley. Hydraulic coordinates
are frozen for that dry apron too, and its constraints survive the later clipped
water-contact insertion. This closes the gap where a correctly graded waterline
could leave a dip in the dry shoulder behind a waterfall. Original ocean openings
stay protected. The streaming cache generation changes so rebuilt terrain cannot
reuse older waterfall geometry.

### Riverbank reeds and rushes

Both reeds and rushes grow only along rivers. They share Island's pre-carve
sea-proximity rule: the original sea mask is captured before final channel
excavation, stays full for 2 m and fades to zero over 20 m of surface distance.
Bank-contact tessellation interpolates this preserved map. Ordinary sea shores
are excluded; river channels excavated below sea level can still receive plants
where the map identifies inland terrain rather than the original ocean fringe.
Above sea level, plants follow the clipped river-water boundary. Reeds occupy
the inner row and rushes the outer row, within a 0.8 m bank band. The existing
soil, slope, temperature, waterfall clearance and dry-root checks still apply.
Placement runs on a worker; shared meshes, 60 m visibility and the existing
instance budgets keep streaming bounded. F1 → **Riverbank plants** controls both
species, density and **Inspect riverbank**; CLI: `--no-reeds`, `--no-rushes`,
`--reed-density` and `--view reeds`.

## Atmosphere and volumetric clouds

The atmosphere is a true planet-centred scattering shell, visible from both
surface and orbit. Bevy's scattering lookup textures use metre-based optical
coefficients adjusted to the small planet, with a persistent 64-pixel sky-light
probe. The existing directional sun drives atmospheric and cloud lighting.

Clouds fill a spherical volume with distinct lower cumulus and upper cirrus.
A dedicated periodic 3D coherent/Worley texture gives the lower clouds rounded
billows, eroded edges and uneven tops, grouped into wider cloud banks. The upper
layer is thinner and feathered along the local wind. Multi-step sunlight
attenuation gives the bodies darker interiors and illuminated edges. Both layers
remain independent of the camera, with no longitude or polar seams, and extend
beyond the terrain silhouette when viewed from orbit.

Coverage, density, formation size, minimum cloud base and thickness are live
controls under **Atmosphere & clouds**. The defaults are 45 m minimum base,
55 m thickness and 90 m formation scale. In simulated weather, **Keep cloud base
above mountains** uses a conservative local terrain ceiling plus 20 m clearance,
so a distant mountain does not lift sea clouds everywhere. Disable it to let
clouds surround mountain tops. The manual procedural fallback uses global terrain
clearance. The atmosphere always extends at least 20 m above the highest possible
cloud top (the conservative base plus 2.5 times the thickness).

Low quality uses quarter-width/height cloud buffers and 16 view samples.
Balanced uses half resolution and 24 samples both on the ground and in orbit,
retaining the finer silhouettes from space. High uses half resolution and
40 samples. Long grazing paths increase sampling up to 80 steps, keeping cloud
edges resolved both from space and when looking across the sky from the ground.
Opaque and transmissive final depth stop the cloud march. Depth-aware upsampling
keeps cloud fog off foreground terrain, grass and water. Temporal reconstruction
accumulates only cloud radiance/transmittance, follows camera and wind motion,
and rejects changed depth, disocclusions and vanished clouds. Histories reset
for regeneration, changed weather settings, teleporting and viewport changes.
History weighting also follows climate advancement: calm or paused weather
retains fine detail, while accelerated weather reduces accumulation.
The checkbox disables reconstruction for comparisons.

Cloud shadows use a dedicated 256²×6 global optical-depth cube, integrating
twelve samples through the cloud shell toward the sun. Terrain at every LOD,
including orbital views, and water, rocks, grass and trees share this projection.
Its 3D noise repeats on all axes, matching the visible cloud volume even when
the seed offsets lie beyond one noise tile. The map follows the same weather/wind
as the visible volume, refreshes one face
per frame, and rebuilds all six when weather settings or the planet change.
Camera movement does not reset it. Receivers above the layer remain unshadowed;
receivers inside it use the remaining optical path. The **Cloud shadows** slider
controls strength without hiding the visible clouds.

Rivers and ocean sample a separate persistent 64²×6 sky/cloud reflection cube,
refreshing one face per frame and all six after a reset. The reflection's cloud field and illumination
match the volume; its clear-sky colour and foreground cloud haze approximate
the atmosphere instead of sampling Bevy's exact scattering lookup tables.
Cached shadows approximate attenuation of aggregate surface lighting, with an
indirect-light floor. These approximations keep weather updates bounded without
rewriting terrain materials or adding a cloud march to every water fragment.

The 3D camera renders in HDR; clouds composite after SSAO and before underwater
extinction and tone mapping. The UI remains a separate overlay. **Sky** frames
the atmosphere from near the ground; **Clouds** places the camera within the
current cloud layer. These views also work from the command line:

```sh
cargo run -p planet-bevy -- --view sky
cargo run -p planet-bevy -- --view clouds --cloud-coverage 0.65
cargo run -p planet-bevy -- --cloud-quality low --no-cloud-temporal
cargo run -p planet-bevy -- --environment-paused --sun-elevation -15
cargo run -p planet-bevy -- --no-atmosphere --no-clouds
python3 planet-bevy/tools/check_clouds.py
python3 planet-bevy/tools/check_environment.py
```

Captures include environment settings and settled offscreen frame-interval
statistics in their `.png.txt` metadata. Those intervals are end-to-end timings,
not GPU timestamp measurements.

## Planet chunks, LOD and streaming

The finished terrain and rivers are clipped into an icosahedral hierarchy.
Depth 2 gives 320 spatial cells; depth 0–3 gives 20, 80, 320 or 1280 similar-area
cells. Terrain and river patches are counted separately from the ocean. Clipping
preserves the existing planar geometry and interpolates shared positions,
normals and colours identically across every cell edge.

Each terrain patch has four LODs generated from the final surface. Every
boundary vertex is fixed at every LOD so neighbouring cells meet exactly.
LOD edge collapses reject new triangles narrower than a 10:1 longest-edge to
minimum-altitude ratio and stop vertices growing beyond 16 incident faces.
Existing narrow clipping triangles may remain, but cannot become thinner.
This can retain extra geometry beside dense chunk seams rather than stretching
those seams into large fans. Collapse priorities include both endpoints' error
bounds so simplification spreads across the patch instead of growing one hub.
Terrain LOD1–3 allow interior river beds, banks and shoreline features to collapse
normally. River water uses
its full authored mesh only where terrain is actually displaying LOD0; coarser
terrain receives a baked river texture instead. Screen-space error and hysteresis select detail; a resident
finer mesh remains visible while a replacement is loading.

The **Chunks & streaming** controls toggle horizon culling and chunk colours,
force an LOD, adjust the pixel-error target and detail-memory budget, and rebuild
at another chunk depth. Counts show rendered patches, horizon/frustum rejection,
LOD distribution and estimated GPU mesh/texture bytes. Coarse fallback geometry is
always resident in addition to the adjustable detail budget. Nearby detail is
prefetched; unused fine geometry is released after a grace period or under
memory pressure. A budget reduction falls back to coarse meshes without holes.

Terrain LOD1–3 recover LOD0 lighting detail through baked normal and ambient
occlusion maps, using Island's chart-atlas approach. Each simplified chunk has
its own UV charts, while one finest-terrain sampler supplies normals and AO
across chunk borders. RGB stores the correction from each LOD's vertex normal
to the finest surface normal, so retained bank detail stays sharp even when
an atlas cannot resolve every narrow bank triangle. AO probes use metre-scale distances in the local tangent
plane, with spherical curvature removed. LOD0 uses its original vertex normals;
river and sea geometry retain their existing shading. Flat-shading inspection
bypasses the maps so face normals remain visible.

**LOD normal + occlusion maps** toggles the effect immediately. **Surface**
selects shaded, normals or occlusion inspection. The command-line equivalents
are `--lod-surface-maps on|off` and `--surface-view shaded|normals|occlusion`.
Base atlas targets are 256, 128 and 64 pixels for LOD1, 2 and 3; extra chart rows
preserve thin cut-boundary triangles. Eight-pixel gutters and a maximum of
two additional mip levels prevent filtering across unrelated charts. Atlas UVs,
linear normal/AO pixels and a one-byte river-coverage mask participate in caching
and the streaming budget, including their mips. Four coverage samples per texel
soften narrow river edges. Texture assets are released with their meshes. Baking runs in the
background on the first preparation of a world, then reuses disk results.

The **Rivers** toggle applies to both water meshes and river textures. The texture
is independent of the normal/AO toggle. LOD0 water is requested only for cells
whose terrain is displaying LOD0; after a budget downgrade it is hidden in the
same update, preventing floating water over simplified ground. Distant river
fallbacks have no mesh payload. Source hydrology and first-person collision
still use the finest terrain.

Horizon tests use height-aware patch bounds and an inscribed sphere computed
from triangle interiors across all terrain LODs. This stays conservative below
sea level and allows mountains to remain visible beyond the sea-level horizon.
Disabling horizon culling keeps normal camera-frustum culling enabled.

Versioned, checksummed mesh/atlas files and a world index live in
`target/planet-chunks/`. Their key includes complete source geometry, attributes,
chunk depth, physical radius and the algorithm version. Background tasks preprocess/cache new
worlds and read requested fine meshes; only GPU installation runs on the main
thread. Missing or corrupt fine files trigger rebuilding while coarse geometry
remains visible. Captures wait for streaming to settle and save chunk statistics
beside the PNG as `.png.txt`.

This streams render geometry. The procedural simulation, source terrain and
exact collision index remain global CPU data, so drainage stays continuous and
click-to-land has authoritative ground available immediately. The first run
prepares the chunk cache; subsequent identical worlds reuse it. **Edges** / **W**
renders wireframes directly on the active terrain chunk meshes, including
streaming fallbacks and mixed LODs. Edges share terrain visibility and update
with LOD switches; no separate full-resolution overlay mesh is retained.

```sh
# Inspect partition boundaries and disable horizon rejection for comparison.
cargo run -p planet-bevy -- --chunk-colours --no-horizon

# Force full detail, or use a tighter/looser automatic pixel-error target.
cargo run -p planet-bevy -- --lod 0 --chunk-budget-mb 192
cargo run -p planet-bevy -- --lod auto --lod-error 2 --chunk-level 2
```

```sh
# Validate/export without creating a GPU or a window.
cargo run -p planet-bevy -- --validate-only --export planet.obj

# Capture the terrain offscreen to a new PNG.
cargo run -p planet-bevy -- --hide-controls --screenshot planet.png

# Inspect the original undeformed spherical triangulation.
cargo run -p planet-bevy -- --sphere-only --wireframe

cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
python3 planet-bevy/tools/check_water_optics.py # native GPU reflection/refraction regression
```

Use `--help` for seed, count, radius, and sweep-axis options. The initial
all-face scan and exhaustive validation have quadratic cost; point counts are
limited to 4–8192 for the initial Delaunay sphere. Subsequent conforming
refinement has no vertex-count budget: every requested terrain, river and
waterfall subdivision runs unless its eligible surface selection is empty. There is no
one-million terrain reservation or two-million final-mesh cap. Indices still
use the renderer's `u32` format, and refinement buffer reservations report
allocation errors. Very small random sets can fail whole-sphere coverage and
are rejected with a seed/count diagnostic. Trees, caves, atmosphere, animated water and generation animation are later
adaptations.

## Sun shadows and depth-buffer ambient occlusion

**Lighting & ambient occlusion** in the parameter panel controls sun shadows,
physical shadow distance/bias, AO strength/radius, 6/10/12 samples, half resolution
and an AO-only diagnostic. The same controls appear when releasing the mouse with
Tab in first person. These controls take effect without regenerating the planet.

The sun uses four 2048-square shadow cascades, Gaussian PCF filtering and a
300 metre surface range, following the Unity project's lighting configuration.
Distances and the 2 cm depth bias are converted to the viewer's normalized units.
The receiver also uses Bevy's 1.8-texel normal offset on both bodies, at the
surface and from orbit. This scales with each cascade's footprint to suppress
Sun-aligned self-shadow stripes while keeping close-up contact shadows.
Orbital views expand the cascades to include the planet. Terrain outside the
camera frustum can still cast shadows from its resident LOD; the camera's own
frustum culling and planet horizon culling remain active. Terrain and stones cast
shadows, while water and fur shells receive them. Modest ambient skylight keeps
shadowed rock detail visible.

Indirect ambient and sky-probe light follows radial solar elevation at each
surface point. A broad twilight band fades skylight from full strength at
8.6° solar elevation to the existing 4% night floor below −20.5°. A quintic
curve joins both ends gently, avoiding a sharp shoulder along the terminator.
Terrain at every LOD, stones, grass, trees,
river/ocean bodies and foam share this fade. Cached water-sky reflections follow
the same local factor, so a day-side orbital sky probe cannot illuminate the
night-side sea. Direct sun lighting retains its existing shadowing. Clouds
and atmospheric haze use a soft planetary penumbra centred on their own raised
horizon, so high clouds retain sunset light after the ground enters night.
Twilight illumination shifts progressively from neutral daylight through amber
to red, then releases the tint into the dim night floor. Terrain, vegetation,
water bodies, foam, reflections and waterfall mist share the same radial colour
filter; cloud colour follows its altitude-adjusted sunset. Existing light is
filtered rather than adding an emissive ring around the planet.

AO uses an independent WGSL hemisphere-probe implementation of the Unity effect.
Its defaults match OpenSeaWorld's settings: strength 0.3, radius 0.05 metres,
12 samples at full resolution. It reads the completed opaque depth buffer after
the clipped grass shells and reconstructs view-space positions and normals.
Two bilateral blur passes and geometry-aware upsampling preserve silhouettes;
empty sky depth stays unchanged. AO composites before tone mapping and UI, and
works alongside the existing baked LOD material occlusion. FXAA handles screen
antialiasing with the single-sample, readable final depth buffer.

The native GPU regression probe `python3 planet-bevy/tools/check_depth_ao.py`
executes the actual AO shader against steep planar depth, empty sky and an
occluding surface at both resolutions, including texel-boundary rounding.

For a broader cavity effect, try radius 1.5 metres and strength 0.6. Command-line
comparisons include `--no-shadows`, `--no-ssao`, `--shadow-distance 300`,
`--shadow-bias 0.02`, `--ao-radius 1.5`, `--ao-intensity 0.6`, `--ao-samples 12`,
`--ao-half` and `--ao-only`.

## Unity Island ground shading

Planet uses the `Motu/Terrain Unified` ground shader ported to WGSL. It keeps
Island's recipe/procedural transitions, height blending, 37–45 degree rock
shoulder, grass ground colour, noisy snow line, detail normals, local occlusion,
wet banks and shared eight-step parallax ray. Nearby LOD0 terrain also uses the
sixteen-layer `Motu/Terrain Grass` fur port described below.

With **Weather** enabled, snow follows the local simulated freezing altitude:
colder regions have a lower snow line, while warmer regions have a higher one.
The shared terrain and grass coverage shader updates at every LOD as weather
changes, without regenerating terrain. It uses filtered, interpolated weather
snapshots and the temperature's mean terrain reference height, so mountain
cooling is not counted twice. The vertical response matches the existing small
planet weather model (0.13 K per terrain metre, about 7.7 m per degree).
The existing patch noise and slope rules remain, and submerged ground is
excluded. If weather is disabled or still initializing, the fixed 100 m snow
line is used. This changes visible coverage; it does not simulate snow depth or
accumulation. `python3 planet-bevy/tools/check_snow.py` exercises the actual
weather shader on the GPU, including climate changes, cube seams, reference
height, snapshot blending and the disabled fallback.

Elevation is distance from the original sea sphere; slope uses the normal's dot
product with radial up. Physical material sizes remain 2/2/4/2/3/2 metres as in
Unity. Terrain recipes and fur grass share radial Lambert equal-area hemisphere
UVs measured on the sea sphere. North and south meet as a mirror at the equator;
the poles map to the centres of the two discs, without a longitude cut or pinching.
Vertex elevation does not move the UVs. Equal area keeps the grass density
consistent, with bounded directional stretch towards the equator. Normal-map
surface gradients use the mapping Jacobian, including the reflected direction;
a neutral normal map adds no tilt. Mip selection uses the maximum local UV
stretch rather than derivatives across a wrap seam. Parallax fades beyond
8–24 metres, and mipmapped 3D noise
filters subpixel patches in orbit. Existing streamed LOD normal/occlusion maps
and coarse river masks remain independent of the ground texture projection.

The generator supplies hardness, loose soil cover, carved river bed and coastal
coverage. The fallen-stone recipe uses the local rock placement mask. Forest-floor
coverage stays empty until Planet has a tree placement field.
The six recipe layers are baked from the same native library used by Unity,
using its default palette, and embedded into the viewer. Three shared texture
arrays plus the cliff-noise volume use about 25 MiB outside the per-chunk budget;
their full mip chains are filtered independently per material. No Island
checkout, Unity installation or native plugin is needed to run Planet.

### Grass, stones and boulders

**Surface detail** is a collapsible parameter section with immediate grass,
stone and large-boulder toggles, grass height/density and rock density controls.
`--view grass --lod 0` starts a close inspection of a suitable grassy slope.

Grass reuses the active LOD0 terrain buffers for sixteen clipped shells, with
Island's warped tuft pattern, random blade heights, colour field, tangent wind
and 10–20 metre stochastic distance fade. Growth follows the terrain normal;
slope and elevation use radial up. A single radial tuft field mirrors between
hemispheres at the equator, with no blend between separate planar patterns.
Coverage excludes rivers, bare rock, beaches, snow and rock footprints.
Soil richness determines grass coverage: rich soil supports continuous grass,
and bare dirt patches collect on poorer, stripped ground. A gradual response
favours grass even on poor soil, keeping bare coverage near the roughly 10%
goal on the saved terrain. Noise shapes patches within soil-poor regions;
it does not punch holes into rich ground. Interiors show
full dirt with no blades, with blending confined to their boundaries. The area
varies with the planet's soils. Ground colour at every LOD and the close-up
shells share this mask. Forest floors retain their own coverage.
Shells are removed when their source chunk leaves LOD0 or the camera is more
than 30 metres above the ground.

Stones retain Island's irregular, partly buried icosahedral cages and material
noise. The small population has 10–30 cm diameters, with occasional 30–60 cm
stones; river stones are 6–22 cm. Large boulders are 2–6 metres across, with two
rounds of subdivision and smoothing. Their bounding spheres support first-person
collision. Steep land faces seed downhill drops; river beds seed river stones.
Planet uses bounded quasi-static downhill settling instead of Island's full
sphere-drop simulation. It rejects overlapping rocks and support deeper than
10 metres below sea level, without Island's perimeter constraints.

A camera-local background worker owns a small terrain snapshot. Placement is
seeded by source face and planet seed, and geometry is grouped by the same
spherical cells as terrain. Rock meshes draw within 80 metres only while their
owning terrain is visible LOD0. A shared 512-square local mask blends fallen-stone
ground coverage and keeps grass out of rock footprints. Repartitioning,
regeneration and bed-view changes discard obsolete detail jobs and meshes.
Rock buffers and the 1 MiB mask are separate from the terrain streaming budget;
grass shares existing mesh buffers.

`planet-bevy/assets/terrain/source.json` records the recipes' source hashes,
palette, tile sizes and normal convention. To refresh the recipe pixels after
building Island's native plugin, run:

```sh
python3 planet-bevy/tools/bake_island_materials.py .
```

## Planet terrain contract

Sea level is the original sphere radius R. A terrain vertex is
`direction * R * (1 + relative_elevation)`; local down is `-direction`.

The **Planet & terrain → Initial noise layers** section has three independent
layers. Each has a noise type (**Fractal**, **Ridged fractal**, or **Voronoi
plates**), frequency and relative height weight. Higher frequency makes smaller
features; zero weight disables a layer. Weights normalize before the overall
**Relief** multiplier and **Land bias** are applied, keeping radial bounds and
sea level predictable. Click **Generate** to apply edits; **Previous** restores
the previous settings and terrain together.

**Classic blend** preserves the existing seed layouts: 78% continental fractal
at frequency 2.2, 22% detail fractal at 12, and a disabled third Voronoi layer at 3.
**Voronoi plates blend** sets those weights to 58%, 17% and 25%. The cellular
option uses domain-warped nearest-site boundaries for broad interiors and
connected mountain-like ridges. It is a tectonic-style pattern, not a physical
plate simulation. All types sample fixed 3D coordinates, including the poles
and longitude seam. Existing later erosion, refinement and river stages still
apply; disabling all three layers also disables refinement's extra noise.

```sh
cargo run -p planet-bevy -- --noise-preset plates
cargo run -p planet-bevy -- --noise-1-frequency 1.4 --noise-2-weight 0.3 --noise-3-weight 0.6
cargo run -p planet-bevy -- --noise-2-type ridged --noise-3-type voronoi --noise-3-frequency 4
```

The original `--continental-frequency` and `--detail-frequency` flags remain
aliases for the frequencies of layers 1 and 2.

### Remembered settings

The viewer startup preset uses the reviewed local configuration with **seed 42**:
2000 m radius, 4096 initial points, relief 0.2, 32 tectonic steps, belt width 1,
branching 1, microrelief 0.25, eight impacts per stage, erosion strength 6,
two hydraulic sweeps and four thermal passes. Rendering starts with the selected
soil colour, rock density 0.5, forest density 4, AO strength 1, a 300 m atmosphere
and a five-minute day. **Defaults** restores this generation preset; the soil
colour **Reset** restores its soil colour. Native library defaults and the
embedded textures' reference palette remain independent of this viewer preset.

Normal interactive launches remember the last successfully displayed planet,
valid pending generation edits (including seed, noise layers, tectonics, erosion
and refinement), display switches, terrain detail, forests, streaming/LOD,
lighting, water/ocean, atmosphere/clouds, weather and solar controls. Pending
parameters return in the panel while the last successful planet is shown;
press **Generate** to apply them. Simulation elapsed time and walking position
are not part of the settings snapshot.

Edits autosave after a short debounce in a background job. The final pending
edit is flushed on a normal exit, and each file replacement is atomic. On macOS
the file is `~/Library/Application Support/Planet experiment/settings.json`.
Command-line options override saved values. `--no-settings` starts from defaults
without reading or writing the saved file; `--settings-file PATH` uses a separate
file. Screenshot/validation runs use defaults unless a settings file is explicitly
supplied, and never write preferences. Invalid or unsupported files are reported
and ignored; they are left intact until valid settings are changed.

Hydraulic strength now ranges from **0 to 8** in the panel and through
`--erosion-strength`. The existing material-conservation and coastal spike guards
still apply at the higher settings.

### Tectonic drift terrain

Choose **Planet & terrain → Terrain source → Tectonic drift**, then **Generate**.
The noise-layer source remains available for comparison, and **Previous**
restores the complete earlier source/settings/terrain together.

This option seeds 4–64 large spherical Voronoi plates with random tangent drift
directions. Each plate moves by rotation around an axis through the planet's
centre. Actual finite Voronoi edges define narrow mountain/rift belts. Relative
velocity across each edge determines convergence or separation; history is
backtracked with the plate pair's mean motion to accumulate belt strength.
Convergence raises a narrow spine and lower foothills, separation cuts a rift,
and parallel slip is tracked separately for volcanic chain placement. Continental/oceanic collisions shift uplift
towards the continental side. Belt junctions use a maximum instead of adding
spikes, and finite endpoints prevent phantom ranges around whole great circles.
Continental interiors are low plains above the deeper oceanic crust. Compression
hardens the rock and extension weakens it before erosion and river generation.

Controls cover **Plate count**, **Drift steps**, **Drift distance (radians)**,
**Continental plate fraction**, **Continental fragmentation**, **Continental fragment size**,
**Rift basin strength**, **Rift branching levels**, **Mountain belt width**, **Push / pull strength**,
**Mountain ruggedness**, **Volcanic activity**, **Volcano spacing**, and **Noise detail**. Ruggedness varies summit heights,
saddles, belt width and lateral bends along each finite edge. Set it to zero for
an idealised continuous ridge. Increasing steps improves integration of the same total
drift; it does not multiply uplift. Zero drift disables boundary deformation.
Zero noise detail uses only plate-derived heights. Detail gently bends the
height belts and adds small terrain variation; hardness stays geological.
The default spine half-width is about 37 m on a 1 km planet with 16 plates;
foothills taper out to four times that distance. The width control scales both.
History snapshots are reduced to force samples along final edges, so elapsed
drift does not smear a range into a broad mound. Meshes are processed in place.

**Continental fragmentation** (default 0.75, range 0–1) gives the crust irregular
continental pieces carried by their plates, rather than making each continent
follow an entire smooth plate cell. **Continental fragment size** (default 1,
range 0.35–2) controls their relative scale. Smaller pieces make finer coastal
structure; larger pieces make broader continental margins. Set fragmentation to
zero to compare against the original plate-cell crust. The existing plate-boundary
mountain ranges, volcanoes and fractal side ridges remain in the terrain model.

**Rift basin strength** (default 0.65, range 0–2) adds sinking, branching fault
basins associated with stretching crust. **Rift branching levels** (default 2,
maximum 4) adds progressively smaller branches. Where the basins reach below
the original sea sphere they can form gulfs, straits and offshore fragments.
Set basin strength or branching levels to zero to disable this additional network;
the existing narrow extensional plate-boundary valleys remain. Both crust
fragments and rift basins feed the continuous terrain source before erosion,
river profiles and waterfalls are finalized. Refinement resolves their source
geometry without restoring material already eroded. Sea level stays fixed, and
the stage-by-stage basin fill raises isolated seas above water before the final
river carve.
These are procedural geological approximations, not a crust-mass solver.

The four controls apply with **Generate**, are restored by **Previous** with the
other terrain parameters, and are included in remembered settings. For an
unaffected command-line comparison, use `--no-settings`:

```sh
cargo run -p planet-bevy -- --no-settings --terrain-source tectonics --tectonic-fragmentation 0.9 --tectonic-fragment-scale 0.8 --tectonic-rifts 1 --tectonic-rift-branches 3
cargo run -p planet-bevy -- --no-settings --terrain-source tectonics --tectonic-fragmentation 0 --tectonic-rifts 0
```

**Branching ridge strength** (default 0.8) adds a seeded fractal spur network
on the convex, outward side of bends in compressional ranges. **Branching levels** (default 3, maximum
4) controls recursion: each spur bends along the sphere and forks into shorter,
narrower ridges. Each interior maximum/minimum of the main range's lateral
wobble gets an attachment; recursive branches attach at their parent's bend
joints. Joins start at exactly the parent's crest height, then descend towards
lowland, leaving valleys between neighbouring branches. Strength controls the
height retained farther out instead of lowering the join. Each attachment measures the local
turn in the sphere's tangent plane and points away from its centre of curvature;
recursive subranges follow the same rule. Straight sections and exact inflections
without a clear outward side receive no attachment. Increasing branching levels
preserves the existing coarser network. Ridge junctions take the larger
uplift instead of adding heights, preserving the main crest and avoiding spikes.
Zero strength or zero levels restores the main ranges without side branches.
Zero drift or push/pull strength produces no compressional spur network.

The ridges are continuous source geometry sampled at every terrain stage, so
the existing erosion cuts into and drains them. Local feature selection resolves
small spurs between coarse vertices; Cartesian spatial indexing avoids checking
every branch at every terrain vertex and retains the deep-seabed cutoff away
from observable terrain. Branches own small segment records; the existing mesh
and material arrays are borrowed throughout refinement. The compact plate-history
snapshots remain copied because force integration needs earlier drift states.

```sh
cargo run -p planet-bevy -- --terrain-source tectonics --view mountains
cargo run -p planet-bevy -- --terrain-source tectonics --tectonic-branching 1 --tectonic-branch-depth 4
cargo run -p planet-bevy -- --terrain-source tectonics --tectonic-branching 0
```

Every terrain refinement stage resamples the tectonic source at inserted
vertices, adding only its interpolation residual so existing erosion cuts and
deposits survive. River and waterfall subdivisions retain their frozen routing
and do not resample tectonic heights. **View → Mountains** focuses on a high
sunlit region for inspecting ranges; `--view mountains` selects the same view.

This is a simplified kinematic model, not a mantle/slab or crust-mass solver.
The continental fraction selects a share of plate seeds, not a target land area.
Sea level remains the original sphere; Relief scales the signed height field
and Land bias shifts it. Subsequent smoothing, erosion and bank shaping can
change the coast. Generation output and the panel's sea-area readout
report estimated **sea surface area**, clipping triangles at zero elevation,
rather than treating adaptively sampled vertex counts as area.

```sh
cargo run -p planet-bevy -- --terrain-source tectonics
cargo run -p planet-bevy -- --terrain-source tectonics --tectonic-plates 24 --tectonic-drift 0.4
cargo run -p planet-bevy -- --terrain-source tectonics --tectonic-continents 0.3 --tectonic-deformation 1.5 --tectonic-detail 0
```

The spherical velocity basis follows [GPlates' Euler-pole plate kinematics](https://www.gplates.org/docs/pygplates/sample-code/pygplates_find_divergence_at_subduction_zones_and_convergence_at_ridges);
the uplift, crust and hardness response here are procedural game-terrain rules.

### Volcano chains and impact craters

Tectonic mode places irregularly spaced cones along finite boundary sections
where relative sideways shear dominates compression and extension. Cones have
sloping flanks and a small summit caldera; they participate in the existing
smoothing, erosion and river pipeline. **Volcanic activity** controls uplift
(zero disables it) and **Volcano spacing** spreads the cones along each chain.
Zero drift produces no volcanoes. Belt/cone overlaps use the larger uplift,
avoiding additive spikes. Shear-driven volcanism is an artistic terrain rule:
[USGS describes transform faults as mainly seismic rather than volcanic](https://pubs.usgs.gov/pdf/planet.pdf).

Enable **Impact craters → Generate impact craters**, then press **Generate**.
This works with either terrain source and is enabled in the viewer preset;
use `--no-impacts` for direct terrain comparisons. **Impacts per stage**, **Crater size** and **Impact strength** are
configurable. Each seeded batch targets random directions snapped to current
mesh vertices, avoiding a bias towards dense river meshes. A radial profile
lowers a bowl, raises its rim and blends an ejecta apron into surrounding terrain,
following the [basic crater morphology described by NASA](https://www.nasa.gov/wp-content/uploads/2009/07/impact-craters.pdf).

One batch arrives before initial erosion and another before each terrain
refinement stage. Radius halves per stage, with random variation within each
batch, so older large impacts weather through more erosion stages than the
younger small craters. At the default 4096 starting points and 1 km radius, initial bowl
radii are about 73–183 m; stage-five radii are about 2–6 m. Sizes scale with the
planet and starting-point spacing. Impacts are added before river routing and
never during waterfall refinement. Their cumulative source is bounded for
extreme overlapping impacts. New terrain vertices add the crater source's
interpolation residual, preserving existing erosion rather than restoring
pristine bowls on every pass.

Local refinement also resolves visible volcanic summits and crater rims that
fall between coarse vertices, while retaining the deep-seabed detail cutoff
away from those features. **View → Volcanoes** and **View → Craters** focus on a
large sunlit feature; generation output reports the feature counts. The original
Sphere-only mode disables impacts along with terrain deformation. Very coarse
starting meshes with reduced river refinement can still fail hydraulic bank-coordinate validation; retain
the default three river refinement passes for these terrain features.

```sh
cargo run -p planet-bevy -- --terrain-source tectonics --impacts --view volcanoes
cargo run -p planet-bevy -- --terrain-source tectonics --impacts --impact-count 8 --impact-size 1.5 --view craters
```

In noise-layer mode, three initial layers are evaluated in Cartesian 3D and can displace
every site above or below sea level. No island falloff, perimeter mask,
water-ratio percentile or coastal height remapping is used.

The pipeline adapts the inherited stage order to a sphere: initial heights/geology and soil,
hydraulic erosion with sediment transport/deposition, thermal relaxation,
two broad shared-edge subdivisions followed by up to three curvature-selected
refinements, tangent-plane position relaxation and conservative radial smoothing,
then renewed sequential hydraulic erosion at every stage,
river-corridor refinement, final flow/catchment calculation, cross-section
incision, and final normals/material colours.
The default uses five broad/adaptive refinement stages (`--refinements 0..6`)
and three smoothing passes per stage. Like the island CPU reference, hydraulic
paths run sequentially from high terrain, retain downhill momentum and sediment,
and observe earlier paths' edits. Transport uses area-weighted volumes, hardness,
loose soil, slope-dependent deposition, and terminal sediment fans. Two sweeps per
stage are the viewer default; `--erosion-passes` adds full rainfall/transport sweeps and
`--erosion-strength` controls each sweep's strength. Both increase the shared
stage allowance, so stronger settings can deepen valleys instead of hitting the
same fixed height cap. The cumulative height-change budget remains limited to
one quarter of each vertex's shortest adjacent edge, so converging paths cannot
repeatedly excavate or pile sediment onto a tiny coastal cell. For a clearer
erosion comparison, try strength 2–4 with 4–8 sweeps, then **Generate**. Hydraulic
and thermal erosion are independent; river carving is a separate stage. Terminal sediment spreads
over an angular footprint of at least 0.015 radians, preferring submerged cells;
when that footprint fills, excess travels farther outward. Sediment is conserved
without clamping terrain to sea level. Final fine erosion runs after finishing smoothing and
before river cross sections and water construction. `--erosion-strength 0 --thermal-passes 0` disables erosion for comparisons; channel carving remains a
separate stage. Smooth material weights avoid discrete colour thresholds
outlining triangles.

This is a spherical adaptation rather than identical island output: smoothing
reprojects positions to the sphere and prevents triangle inversions, the sphere's
own curvature does not trigger adaptive detail, and hydraulic excavation is
radial rather than retreating vertices along a planar surface normal. No island
perimeter, ocean-ratio, or sea-plane erosion protection is introduced.

Slopes use radial elevation differences and great-circle distance; rainfall
and transport use solid-angle control areas. Eroded sediment can deposit on
the seabed. The transport budget is an area-weighted height approximation,
not a volumetric fluid or sediment simulation.

By default, each terrain stage retains the largest submerged component as the
global ocean, measured by spherical surface area rather than vertex count.
All other submerged components, including inland impact-crater seas, are raised
to at least **0.5 physical metres above the original sea sphere**. Added height
is recorded as loose basin fill and reported separately from river incision.
The ocean itself and existing dry land are unchanged by this pass; no connecting
channels are excavated and sea level stays fixed.

Filling runs after initial terrain/erosion, impact batches and refinement stages.
The last fill follows final terrain smoothing/erosion, **before river profiles
are built and the final river beds are carved**. Rivers can subsequently cut
through the filled basins; there is no post-carve fill that could plug them or
alter finished waterfalls. A single sea and all-dry worlds need no filling.
**Fill inland seas before river carving** toggles this behavior. Use
`--keep-inland-seas` (or the older alias `--separate-seas`) to disable it. The saved
settings flag remains compatible. Console output and `PlanetTerrain::ocean_passes`
report each stage's sea count, filled components, raised sites and added material.

Submerged ocean vertices are drainage roots. A sea-seeded minimax flood finds
spill routes and prefers downhill neighbours where possible. Lake basins retain
their original radial floor and route rainfall through the spill. River reaches
can discharge into a lake or the sea, and merge through shared receivers on land.
Material removed in final channel
incision is recorded as sediment exported into the water system; deposition of
that final exported material is not simulated. Net material added by bank and
waterfall support is recorded separately in `bank_added_material`; the per-vertex
`bank_lifts` retain the before/after radial height comparison. All-dry worlds have no sea-bound
rivers; neither all-dry nor all-wet worlds are forced into an island shape.

`--relief`, `--land-bias`, noise frequencies, erosion pass counts, and river
catchment/depth are available through `--help`. Elevation amplitudes and channel
depth are relative to R, so terrain generation scales consistently with radius.
The sea is a separate render mesh at R; toggling it does not change terrain.

The default uses two broad tessellations, up to three curvature-selected
refinements, and up to three local corridor refinements. Shared midpoint IDs and conforming transition triangles prevent
cracks. Adaptive terrain subdivision stops below an average angular edge spacing
of 0.0002 radians: **0.2 m at the default 1 km radius**, scaling with radius.
Curvature and the chosen stage count still decide where detail is added; this
is not a uniform 0.2 m grid over the whole globe. All subdivision selections,
including the broad and river stages, skip triangles whose three corners are
deeper than **10 m at the default 1 km radius** (0.01 radii). The ocean shader
already hides the seabed by 9.5 m. Shore-crossing triangles retain detail, and
shared-edge transition splits keep the deep/shallow boundary watertight.
Positional and height smoothing fade between 6 and 10 m depth; deeper sites
remain fixed, including during material-conservation corrections. These depth
thresholds scale with the terrain radius. Frozen deep neighbours still supply
boundary heights to shallow smoothing, avoiding an artificial rise along the
coast. Cuts and fills are balanced by reducing the larger total, preserving
material and the depth fade without lifting unrelated vertices.
Erosion and inland-sea filling
continue to operate independently of this detail selection.
The broad stages add diminishing
3D displacement; later adaptive stages interpolate the existing relief. Each broad/adaptive stage relaxes positions, smooths radial
heights conservatively, and runs hydraulic/thermal erosion. River detail is
added afterward, without re-routing or erosion between its subdivisions. Land and
visible shallows share the conservative smoothing rules. Final channels have
widths that grow downstream, broad-bottomed
beds, and blended bank aprons with smoothed outlines. Terrain is cut before water is constructed.

**Upstream narrowing** under **Rivers & seas** blends the previous catchment-only
widths (0) with a source-to-mouth taper (1, the default). As in Island, growth
combines accumulated flow and distance along the represented river network;
headwaters and tributaries narrow while downstream channels retain their mouth
widths. Widths are shared at junctions and interpolate along every reach, so the
old early catchment cap no longer makes most of a river uniformly wide.

Before river tessellation or waterfall placement, adjacent bank-ring vertices
are pulled inward in the sphere's tangent directions. Centreline, junction-ring
and submerged vertices stay fixed, radial heights are unchanged, and every move
keeps a positive face-orientation margin. Bank shaping, refinement, waterfall
span and final carving use one frozen width field. Finer local edge targets
resolve narrow headwaters down to the existing 0.2 m spacing at the default
radius. Later bank pinning, smoothing, upstream grading and waterfall alignment
remain in their existing order. Change **Upstream narrowing**, then **Generate**;
it is saved with the other settings. CLI: `--river-taper 0..1`.

LOD selection and the streaming memory budget continue to control displayed
and resident chunk detail. Generation still constructs the full detailed
planet, so allowing more refinement increases generation time and CPU memory.
Water triangles share the terrain topology, clip at actual bank intersections,
and share cached edge vertices through confluences; they are not free-floating
ribbons. Every water triangle is checked against its supporting bed plane, and exposed
water edges above sea level must meet that plane.

`--refinements`, `--smoothings`, `--river-refinements`, `--river-width`, `--river-taper`, and
`--river-depth` control these stages. To inspect carving directly:

```sh
cargo run -p planet-bevy -- --view river --no-rivers --no-ocean
# Press B to switch between the carved and pre-carve terrain.
```


## Coupled global weather

Global weather is enabled by default. A deterministic, reduced two-layer
atmosphere evolves pressure, temperature, tangential winds, humidity, condensate
and rainfall on a 64×64×6 cube sphere. Shared finite-volume edge fluxes conserve
air and transported moisture across faces. Solar heating, land/sea thermal
response, topography, Coriolis, evaporation, condensation, convection and rain
supply the forcing and moisture cycle. Cloud water produces the visible low and
upper cloud layers; their density and local winds also drive shadows and sky
reflections. Fine billows add procedural detail to the simulated formations.

The navigable planet remains 1 km in radius. Atmospheric dynamics use a
6,371 km effective climate radius and 600 climate seconds per real second;
wind samples remain in m/s. Ocean wave groups use the actual planet's metres and
real seconds. A directional spectrum (8 directions × 3 wavelengths: 10, 30 and
80 m) grows under
surface wind, travels over water, loses energy at land and shallow boundaries,
and retains swell when wind falls. The renderer reconstructs the dominant
spectrum using 36 globally anchored travelling modes (six irregular axes, both
propagation signs, and three wavelength bands). Each axis has different,
slightly different wavelength offsets, preventing crossing seas from forming the
rectangular lattice produced by the old three-axis reconstruction. Mode energies
are normalized so this spreads the existing wave energy rather than adding
more height; crest phase remains fixed as wind and swell rankings change.
A smooth, wavelength-scaled bend of the wave domain breaks up long straight
crests. The matching analytic phase gradient drives normals, horizontal chop,
and footprint filtering, keeping geometry, foam and underwater masking on the
same wave surface. The bounded domain deformation cannot fold.
This is a bounded visual reconstruction rather than a full spectral ocean renderer.

Grass, trees, ocean foam and mist sample the same local wind. Clouds use the
appropriate atmospheric layer. Weather and ocean animation share the master
pause/speed controls. The original procedural weather and four manual wave
sources remain available with `--no-weather`.

**Global weather simulation** in the parameter panel includes pause, single
step, time speed and shaded/pressure/wind/humidity/cloud/rain/wave/temperature
maps. The wind map includes tangent direction arrows. Hide the visible clouds
when inspecting surface maps. Climate moisture, solar heating and rotation
settings take effect with **Apply climate / restart weather**. A new planet
resets weather to its own seed and topography.

The worker owns simulation and packing buffers. Completed snapshots transfer
through shared immutable bytes into one persistent GPU cube-array image; GPU
uploads do not recreate texture objects or terrain material bindings. Rendering
blends previous/current snapshots, including layer winds and cloud water;
swell mode energies blend independently to avoid opposing-packet cancellation.
Catch-up is bounded, so an overloaded worker slows weather instead of blocking
the render thread. No simulation work depends on the camera or active terrain LOD.

Examples:

```sh
cargo run -p planet-bevy -- --weather-view wind --no-clouds --no-atmosphere
cargo run -p planet-bevy -- --weather-paused --weather-hours 24
cargo run -p planet-bevy -- --weather-speed 2 --view ocean
cargo run -p planet-bevy -- --weather-grid 32 --weather-humidity 1.4
```

`--weather-hours` advances the model on the worker before its first snapshot
(0–240 climate hours); a large value can take some time. `--weather-grid` controls
initial simulation resolution, 4–128 cells per face edge. Rain is currently a
simulated moisture sink and diagnostic field; falling rain particles are not
part of this version. Weather state is reproducible from seed/settings and fixed
steps; it is not currently saved across application restarts.

## Scaled solar system

The planet retains its 1 km sea-level radius. The default Sun has a radius of
109.2 km and the orbit has a semimajor axis of 23,481 km, preserving Earth/Sun
size and distance ratios ([NASA Sun fact sheet](https://nssdc.gsfc.nasa.gov/planetary/factsheet/sunfact.html),
[Earth fact sheet](https://nssdc.gsfc.nasa.gov/planetary/factsheet/earthfact.html)).
The analytic Kepler orbit and axial spin use double precision. Rendering,
streaming and collision stay in the moving planet's local frame, avoiding distant
world-coordinate precision problems. The sky renders the Sun at its calculated
angular size; the Solar system panel shows the heliocentric orbit with enlarged
body markers. It is not a free-flight solar-system camera.

**Solar system** provides independent sidereal day and year periods, axial tilt,
eccentricity, Sun radius and orbital radius. **Apply system / restart weather**
starts the configured system at its epoch and rebuilds weather. The shared weather
clock drives the Sun direction, apparent size, inverse-square irradiance,
terrain/atmosphere/cloud lighting and climate heating. Every atmospheric substep
samples the moving Sun, including warm-up; the weather rotation force follows
the selected day period. Default spin is 24 hours, orbit is 365.256 days and tilt
is 23.44 degrees. **Pause the system and weather** freezes their clocks together.
Weather speed accelerates both; the day/year values remain independent.

```sh
cargo run -p planet-bevy -- --solar-day 12 --solar-year 20 --solar-tilt 30
cargo run -p planet-bevy -- --solar-eccentricity 0.2 --weather-hours 6 --weather-paused
cargo run -p planet-bevy -- --no-solar --sun-elevation 35
```

`--solar-orbit` and `--solar-radius` specify ratios to the planet radius;
`--solar-paused` freezes the system. `--no-solar` restores manual Sun controls and
manual climate rotation. With weather disabled, the solar clock advances using
the configured climate time scale and weather speed.

The weather transport now includes conservative pressure stabilization to damp
stationary cell-alternating modes, and cloud optics reconstruct coverage across
a small geodesic neighbourhood without changing the simulation's physical
budgets. At the planetary limb, reduced-resolution sky/terrain ambiguities use
the actual full-resolution ray; long grazing paths receive additional bounded
samples. These corrections address grid patterns and noisy or missing halo
clouds separately from orbital lighting.

## Balanced cloud lifecycle

Cloud area and in-cloud water density are separate. The worker evolves vapour
and liquid water; a bounded sub-grid total-water distribution diagnoses the
saturated area of each cell. Dense local cloud can therefore have high opacity
without occupying most of the sky. A calibrated formation threshold maps that
area onto the coherent noise volume; the previous condensate-to-coverage boost
is removed. Both layers have independent optical density and precipitation.

Surface temperature responds to sunlight with faster land heating and slower
sea heating. Evaporation uses the surface/air vapour difference, local wind and
water availability. Land draws from a finite soil reservoir, replenished by rain;
excess drains as runoff. Low-level wind convergence and signed terrain lift
cool rising air and warm sinking air. Vertical exchange mixes moisture and
potential temperature, including dry upper air, and concentrates convection in
locally buoyant regions. Phase changes include latent heat, and continuous
fallout removes thin cloud as well as heavy rain, leaving no protected residue.

There is no global coverage quota. **Moisture** changes the water supply;
**Coverage** and **Density** remain appearance controls. The panel's cloud cover
is an estimated column fraction combining both layers with random overlap.
Clear/overcast region diagnostics count cells below 15% or above 85% estimated
column cover. These differ from the fraction of a particular screenshot covered
by clouds, especially along long orbital grazing rays.

The shared GPU field now holds six cubes per snapshot: lower wind/area, upper
wind/area, climate, two swell packets, and separate lower/upper optical densities.
The optical cube also carries the render-only conservative terrain ceiling;
the mean orography used by the weather simulation is unchanged.
Current and previous snapshots occupy one persistent 72-face cube-array texture.
Sky, cloud shadows, reflections, terrain, vegetation, water and mist use the same
interpolated weather state. Wave phases and the solar clock are preserved.

Regression coverage includes ten solar days across multiple seeds, persistent
clear regions and regional contrast, closed atmospheric water flux budgets,
finite land-water recycling, thin-cloud dissipation and independent area/density.
Native GPU probes also verify independent opacity, snapshot interpolation,
planetary-limb rendering, shadows and reflections. `--weather-hours 240` can
start a paused inspection after ten simulated days; long warm-ups run on the
weather worker and may take a few minutes at the full grid resolution.
