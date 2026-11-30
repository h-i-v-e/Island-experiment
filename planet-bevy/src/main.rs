//! A finished spherical mesh with orbit controls; no generation animation.
#![allow(clippy::needless_pass_by_value)]

mod buildings;
mod capture;
mod chunk_cache;
mod chunk_policy;
mod collision;
mod command;
mod details;
mod environment;
mod explore;
mod flight;
mod forest;
mod lighting;
mod lod_material;
mod moon;
mod moonlight;
mod ocean;
mod panel;
mod preferences;
mod solar;
mod stars;
mod streaming;
mod sun;
mod surface;
mod terrain_material;
mod water;
mod waterside;
mod weather;

use std::{
    fs::File,
    io::{BufWriter, Write},
    process,
    sync::Arc,
    time::{Duration, Instant},
};

use bevy::{
    app::{PluginGroupBuilder, ScheduleRunnerPlugin},
    input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollUnit},
    pbr::wireframe::{Wireframe, WireframeConfig, WireframePlugin},
    prelude::*,
    window::{ExitCondition, WindowResolution},
    winit::WinitPlugin,
};
use bevy_egui::{EguiPlugin, EguiPrimaryContextPass, PrimaryEguiContext, input::EguiWantsInput};
use command::{BedView, GenerationMode, RiverDisplay, View};
use planet_rs::PlanetTerrain;

#[derive(Resource, Clone)]
struct Scene {
    terrain: Arc<PlanetTerrain>,
    seed: u64,
    generation: GenerationMode,
    bed: BedView,
    river_display: RiverDisplay,
    no_ocean: bool,
    wireframe: bool,
    smooth: bool,
}

#[derive(Component)]
struct TerrainChunk;

#[derive(Component, Clone, Copy)]
struct Orbit {
    yaw: f32,
    pitch: f32,
    distance: f32,
    focus: Vec3,
    frame: Quat,
    minimum: f32,
    maximum: f32,
}

#[derive(Resource)]
struct InitialOrbit(Orbit);

#[derive(bevy::ecs::system::SystemParam)]
struct ControlsInput<'w> {
    buttons: Res<'w, ButtonInput<MouseButton>>,
    keys: Res<'w, ButtonInput<KeyCode>>,
    motion: Res<'w, AccumulatedMouseMotion>,
    scroll: Res<'w, AccumulatedMouseScroll>,
    initial_view: Res<'w, InitialOrbit>,
    wants: Res<'w, EguiWantsInput>,
}

fn main() {
    if let Err(error) = run() {
        eprintln!("planet-bevy: {error}");
        process::exit(1);
    }
}

#[allow(clippy::too_many_lines)] // Viewer plugin and system registration.
fn run() -> Result<(), Box<dyn std::error::Error>> {
    let Some(startup) = preferences::startup(std::env::args().skip(1))? else {
        println!("{}", command::HELP);
        return Ok(());
    };
    let preferences::Startup {
        command,
        draft,
        store,
    } = startup;
    let started = Instant::now();
    let configuration = panel::Settings::from(&command);
    let chunk_settings = command.streaming;
    let terrain = configuration.generate()?;
    let mesh = &terrain.topology;
    let initial_orbit = environment_orbit(command.view, &terrain, &command.environment)
        .unwrap_or_else(|| initial_orbit(command.view, &terrain));
    println!(
        "Validated seed {}: {} vertices, {} edges, {} triangles; radius {}. Generation + validation: {:.2?}",
        command.options.seed,
        mesh.directions.len(),
        3 * mesh.directions.len() - 6,
        mesh.triangles.len(),
        mesh.radius,
        started.elapsed()
    );
    if let Some(path) = &command.export {
        export_obj(path, &terrain, command.options.seed)?;
        println!("Exported {}", path.display());
    }
    print_terrain_stats(&terrain);
    if command.validate_only {
        return Ok(());
    }
    // Rendering uses a unit sphere, so orbit controls and depth precision work
    // identically for tiny and astronomical physical radii. Export retains units.
    let capturing = command.screenshot.is_some();
    let mut app = App::new();
    let mut parameters = panel::Panel::new(
        &configuration,
        command.panel == command::PanelVisibility::Hidden,
    );
    parameters.restore_draft(&draft, command.view);
    app.add_plugins((
        viewer_plugins(capturing),
        EguiPlugin::default(),
        lod_material::LodMaterialPlugin,
        details::DetailPlugin,
        forest::ForestPlugin,
        ocean::OceanPlugin,
        water::WaterPlugin,
        lighting::LightingPlugin,
        environment::EnvironmentPlugin,
        weather::WeatherPlugin,
        solar::SolarPlugin,
        moon::CompanionPlugin,
        stars::StarPlugin,
        sun::SunBodyPlugin,
        WireframePlugin::default(),
    ))
    .add_plugins(buildings::BuildingPlugin)
    .insert_resource(WireframeConfig {
        default_color: Color::srgb(0.07, 0.14, 0.19),
        ..default()
    })
    .insert_resource(bevy_egui::EguiGlobalSettings {
        auto_create_primary_context: false,
        ..default()
    })
    .insert_resource(parameters)
    .init_resource::<panel::Refresh>()
    .init_resource::<streaming::ChunkWorld>()
    .init_resource::<streaming::StreamingStats>()
    .add_systems(Startup, terrain_material::setup)
    .init_resource::<terrain_material::ColourBaker>()
    .init_resource::<terrain_material::BakedPalette>()
    .add_systems(
        Update,
        (
            terrain_material::rebake_albedo,
            terrain_material::sync_palette,
        )
            .chain(),
    )
    .insert_resource(chunk_settings)
    .insert_resource(command.details)
    .insert_resource(command.appearance)
    .insert_resource(command.lighting)
    .insert_resource(command.ocean)
    .insert_resource(command.water)
    .insert_resource(command.environment)
    .insert_resource(command.weather)
    .insert_resource(command.solar)
    .insert_resource(command.forest)
    .insert_resource(command.waterside)
    .insert_resource(waterside::World::with_view(command.view))
    .insert_resource(forest::Forests::with_view(command.view))
    .init_resource::<explore::Explorer>()
    .insert_resource(buildings::BuildingWorld::with_recipe(
        command.building_recipe.as_deref(),
    ))
    .insert_resource(ClearColor(Color::srgb(0.018, 0.025, 0.045)))
    .insert_resource(Scene {
        terrain: Arc::new(terrain),
        seed: command.options.seed,
        generation: command.generation,
        bed: command.bed,
        river_display: command.rivers,
        no_ocean: command.no_ocean,
        wireframe: command.wireframe,
        smooth: command
            .smooth
            .unwrap_or(command.generation == GenerationMode::Terrain),
    })
    .insert_resource(InitialOrbit(initial_orbit))
    .add_systems(Startup, setup)
    .add_systems(
        Update,
        (
            panel::update_generation,
            controls,
            refresh_scene,
            streaming::prepare_update,
            explore::update,
            streaming::update,
            forest::update,
            waterside::update,
            details::update,
            ocean::update,
            water::update,
            lighting::update.after(moon::MoonUpdate),
            update_edges,
        )
            .chain(),
    )
    .add_systems(
        EguiPrimaryContextPass,
        (panel::draw, panel::apply_view).chain(),
    );
    if let Some(store) = store {
        app.insert_resource(store);
    }
    app.add_systems(Last, preferences::remember);
    if let Some(path) = command.screenshot {
        app.add_plugins(ScheduleRunnerPlugin::run_loop(Duration::from_millis(5)))
            .add_plugins(capture::CapturePlugin { path });
    }
    let result = app.run();
    if result.is_success() {
        Ok(())
    } else {
        Err("viewer failed; see render log".into())
    }
}

fn viewer_plugins(capturing: bool) -> PluginGroupBuilder {
    let mut plugins = DefaultPlugins.set(WindowPlugin {
        primary_window: (!capturing).then(|| Window {
            title: String::from("Planet experiment"),
            resolution: WindowResolution::new(1280, 800),
            ..default()
        }),
        exit_condition: if capturing {
            ExitCondition::DontExit
        } else {
            ExitCondition::OnAllClosed
        },
        ..default()
    });
    if capturing {
        plugins = plugins.disable::<WinitPlugin>();
    }
    plugins
}

fn print_terrain_stats(terrain: &PlanetTerrain) {
    let stats = terrain.stats();
    if terrain.is_moon() {
        println!(
            "Moon recipe: dry highlands, impact basins and basalt maria; reference radius {} m",
            terrain.topology.radius
        );
    }
    println!(
        "Terrain: {} land / {} submerged sites, {} river segments. Relative heights: {:.5}..{:.5}. Sea radius: {}",
        stats.land_vertices,
        stats.submerged_vertices,
        stats.river_segments,
        stats.minimum_elevation,
        stats.maximum_elevation,
        terrain.topology.radius
    );
    println!(
        "Refinement vertices: {:?}; carved sites: {}; max cut: {:.6} R; water triangles: {}",
        terrain.refinement_vertices,
        stats.carved_vertices,
        stats.maximum_channel_depth,
        stats.water_triangles
    );
    println!("Ocean: {} connected component(s)", stats.sea_components);
    println!(
        "Sea coverage (sphere-area estimate): {:.1}%",
        stats.submerged_area_fraction * 100.0
    );
    println!("Waterfalls: {}", terrain.waterfalls.len());
    println!(
        "Geology: {} volcanic cones, {} impact craters",
        terrain.volcanoes.len(),
        terrain.impact_craters.len()
    );
    for pass in &terrain.ocean_passes {
        println!(
            "Ocean {:?}: {} -> {} seas, {} inland sea(s) filled, {} raised / {} sites",
            pass.stage,
            pass.seas_before,
            pass.seas_after,
            pass.filled_seas,
            pass.filled_vertices,
            pass.vertices
        );
    }
}

fn export_obj(path: &std::path::Path, terrain: &PlanetTerrain, seed: u64) -> std::io::Result<()> {
    let mesh = &terrain.topology;
    let mut file = BufWriter::new(File::create(path)?);
    writeln!(
        file,
        "# Planet experiment; seed {seed}; sea radius {}",
        mesh.radius
    )?;
    for vertex in 0..mesh.directions.len() {
        let point = terrain.position(vertex);
        writeln!(file, "v {:.17} {:.17} {:.17}", point.x, point.y, point.z)?;
    }
    for [a, b, c] in &mesh.triangles {
        writeln!(file, "f {} {} {}", a + 1, b + 1, c + 1)?;
    }
    file.flush()
}

fn setup(
    mut commands: Commands,
    target: Option<Res<capture::CaptureTarget>>,
    initial_view: Res<InitialOrbit>,
) {
    commands.spawn((
        DirectionalLight {
            illuminance: 12_000.0,
            shadow_maps_enabled: true,
            shadow_depth_bias: 0.000_02,
            shadow_normal_bias: DirectionalLight::DEFAULT_SHADOW_NORMAL_BIAS,
            ..default()
        },
        lighting::Sun,
        bevy::light::CascadeShadowConfig::default(),
        Transform::from_xyz(-3.0, 4.0, 5.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    let orbit = initial_view.0;
    let mut camera = commands.spawn((
        Camera3d {
            depth_texture_usages: (bevy::render::render_resource::TextureUsages::RENDER_ATTACHMENT
                | bevy::render::render_resource::TextureUsages::TEXTURE_BINDING)
                .into(),
            ..default()
        },
        Msaa::Off,
        bevy::camera::Hdr,
        bevy::post_process::bloom::Bloom {
            intensity: 0.12,
            prefilter: bevy::post_process::bloom::BloomPrefilter {
                threshold: 2.0,
                threshold_softness: 0.5,
            },
            ..bevy::post_process::bloom::Bloom::NATURAL
        },
        bevy::core_pipeline::prepass::DepthPrepass,
        bevy::anti_alias::fxaa::Fxaa::default(),
        bevy::pbr::ScreenSpaceTransmission::default(),
        bevy::light::ShadowFilteringMethod::Gaussian,
        lighting::AoSettings::new(&lighting::LightingSettings::default(), 1000.0),
        Projection::Perspective(PerspectiveProjection {
            near: 0.00005,
            far: 50.0,
            ..default()
        }),
        bevy::ui::IsDefaultUiCamera,
        orbit_transform(&orbit),
        orbit,
    ));
    if let Some(target) = &target {
        camera.insert(target.render_target());
    }
    let mut ui_camera = commands.spawn((
        Camera2d,
        Msaa::Off,
        bevy::camera::visibility::RenderLayers::none(),
        Camera {
            order: 1,
            output_mode: bevy::camera::CameraOutputMode::Write {
                blend_state: Some(bevy::render::render_resource::BlendState::ALPHA_BLENDING),
                clear_color: ClearColorConfig::None,
            },
            clear_color: ClearColorConfig::Custom(Color::NONE),
            ..default()
        },
        PrimaryEguiContext,
    ));
    if let Some(target) = target {
        ui_camera.insert(target.render_target());
    }
}

fn geology_orbit(view: View, terrain: &PlanetTerrain, sun: planet_rs::DVec3) -> Option<Orbit> {
    if view == View::Mountains {
        return mountain_orbit(terrain, sun);
    }
    let candidates: Vec<_> = match view {
        View::Volcanoes => terrain
            .volcanoes
            .iter()
            .map(|v| (v.centre, v.angular_radius))
            .collect(),
        View::Craters => terrain
            .impact_craters
            .iter()
            .map(|c| (c.centre, c.angular_radius * 1.8))
            .collect(),
        _ => return None,
    };
    let ground = |p: planet_rs::DVec3| {
        terrain
            .topology
            .directions
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.dot(p).total_cmp(&b.1.dot(p)))
            .map_or(0.0, |(i, _)| terrain.elevations[i])
    };
    let pick = |daylight: bool| {
        candidates
            .iter()
            .filter(|&&(p, _)| (!daylight || p.dot(sun) > 0.3) && ground(p) > 0.001)
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .copied()
    };
    let (p, r) = pick(true).or_else(|| pick(false))?;
    let up = surface::vector(p);
    let frame = Quat::from_rotation_arc(Vec3::Y, up);
    let light = frame.inverse() * surface::vector(sun);
    #[allow(clippy::cast_possible_truncation)] // Normalized rendering coordinates.
    let (height, distance) = (
        ground(p).max(0.0) as f32,
        (r * 5.0).clamp(0.025, 0.9) as f32,
    );
    Some(Orbit {
        focus: up * (1.0 + height),
        frame,
        yaw: light.x.atan2(light.z),
        pitch: 0.85,
        distance,
        minimum: 0.005,
        maximum: 4.0,
    })
}

fn mountain_orbit(terrain: &PlanetTerrain, sun: planet_rs::DVec3) -> Option<Orbit> {
    let best = |daylight: bool| {
        terrain
            .elevations
            .iter()
            .enumerate()
            .filter(|(i, h)| {
                **h > 0.0 && (!daylight || terrain.topology.directions[*i].dot(sun) > 0.3)
            })
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(i, _)| i)
    };
    let i = best(true).or_else(|| best(false))?;
    let up = surface::vector(terrain.topology.directions[i]);
    let frame = Quat::from_rotation_arc(Vec3::Y, up);
    let light = frame.inverse() * surface::vector(sun);
    Some(Orbit {
        focus: surface::vector(terrain.normalized_position(i)),
        frame,
        yaw: light.x.atan2(light.z),
        pitch: 0.85,
        distance: 0.45,
        minimum: 0.005,
        maximum: 4.0,
    })
}

fn wide_orbit(view: View) -> Orbit {
    Orbit {
        yaw: 0.45
            + if view == View::Back {
                std::f32::consts::PI
            } else {
                0.0
            },
        pitch: 0.25,
        distance: if view == View::System { 7.5 } else { 3.5 },
        focus: Vec3::ZERO,
        frame: Quat::IDENTITY,
        minimum: 1.15,
        maximum: 12.0,
    }
}

#[allow(clippy::cast_possible_truncation)] // Rendering uses normalized f32 positions.
fn initial_orbit(view: View, terrain: &PlanetTerrain) -> Orbit {
    if let Some(orbit) = sun::initial_inspection(view, terrain.topology.radius) {
        return orbit;
    }
    if view == View::Moon {
        return if terrain.is_moon() {
            wide_orbit(View::Front)
        } else {
            moon::inspection_orbit(terrain.topology.radius)
        };
    }
    let mut orbit = wide_orbit(view);
    if matches!(view, View::Waterfall | View::Mouth)
        && let Some(fall) = terrain
            .waterfalls
            .iter()
            .filter(|fall| view != View::Mouth || fall.lower_surface <= 0.0)
            .max_by(|a, b| {
                let score = |fall: &planet_rs::Waterfall| {
                    (fall.upper_surface - fall.lower_surface)
                        * (1.2
                            + fall
                                .direction
                                .dot(planet_rs::DVec3::new(-3.0, 4.0, 5.0).normalize()))
                };
                score(a).total_cmp(&score(b))
            })
    {
        orbit.focus =
            surface::vector(fall.lip * (1.0 + (fall.upper_surface + fall.lower_surface) * 0.5));
        orbit.frame = Quat::from_rotation_arc(Vec3::Y, surface::vector(fall.lip));
        let direction = orbit.frame.inverse() * surface::vector(fall.direction);
        orbit.yaw = direction.x.atan2(direction.z);
        orbit.pitch = 0.3;
        orbit.distance =
            (surface::vector(fall.lip * fall.half_width).length() * 6.0).clamp(0.015, 0.08);
        orbit.minimum = 0.002;
        orbit.maximum = 0.5;
    }
    if view == View::River {
        let candidate = terrain
            .rivers
            .iter()
            .filter(|river| terrain.elevations[river.from] > 0.008)
            .max_by(|a, b| {
                let score = |river: &planet_rs::RiverSegment| {
                    river.catchment
                        * (1.2
                            + terrain.topology.directions[river.from]
                                .dot(planet_rs::DVec3::new(-3.0, 4.0, 5.0).normalize()))
                };
                score(a).total_cmp(&score(b))
            });
        if let Some(river) = candidate {
            orbit.focus = surface::vector(terrain.normalized_position(river.from));
            orbit.frame = Quat::from_rotation_arc(
                Vec3::Y,
                surface::vector(terrain.topology.directions[river.from]),
            );
            orbit.distance = 0.075;
            orbit.pitch = 0.85;
            orbit.minimum = 0.01;
            orbit.maximum = 0.5;
        }
    }
    if view == View::Grass
        && let Some(grass) = grass_orbit(terrain)
    {
        orbit = grass;
    }
    environment_orbit(view, terrain, &environment::EnvironmentSettings::default())
        .or_else(|| ocean::inspection_orbit(view, terrain))
        .unwrap_or(orbit)
}

#[allow(clippy::cast_possible_truncation)] // Rendering uses normalized f32 positions.
fn grass_orbit(terrain: &PlanetTerrain) -> Option<Orbit> {
    let light = planet_rs::DVec3::new(-3.0, 4.0, 5.0).normalize();
    let radius = terrain.topology.radius;
    let mut water_support = vec![false; terrain.elevations.len()];
    for &face in &terrain.river_surface.terrain_faces {
        for i in terrain.topology.triangles[face] {
            water_support[i as usize] = true;
        }
    }
    let candidate = (0..terrain.elevations.len())
        .filter(|&i| {
            let up = terrain.topology.directions[i];
            let elevation = terrain.elevations[i] * radius;
            !water_support[i]
                && elevation > 2.0
                && elevation < 75.0
                && terrain.normals[i].dot(up) > 0.97
                && terrain.channel_depths[i] < 0.02 / radius
        })
        .max_by(|&a, &b| {
            let score = |i: usize| {
                terrain.soil_depth[i].min(0.006) * (1.2 + terrain.topology.directions[i].dot(light))
            };
            score(a).total_cmp(&score(b))
        })?;
    let up = surface::vector(terrain.topology.directions[candidate]);
    let frame = Quat::from_rotation_arc(Vec3::Y, up);
    let local_light = frame.inverse() * surface::vector(light);
    Some(Orbit {
        focus: surface::vector(terrain.normalized_position(candidate))
            + up * (0.07 / radius as f32),
        frame,
        yaw: local_light.x.atan2(local_light.z),
        pitch: 0.28,
        distance: 5.0 / radius as f32,
        minimum: 0.5 / radius as f32,
        maximum: 0.5,
    })
}

#[allow(clippy::cast_possible_truncation)] // Physical metre heights become normalized GPU positions.
fn environment_orbit(
    view: View,
    terrain: &PlanetTerrain,
    settings: &environment::EnvironmentSettings,
) -> Option<Orbit> {
    if matches!(view, View::Mountains | View::Volcanoes | View::Craters) {
        return geology_orbit(
            view,
            terrain,
            planet_rs::DVec3::from_array(settings.sun_direction().to_array().map(f64::from)),
        );
    }
    if !matches!(view, View::Sky | View::Clouds) {
        return None;
    }
    let land = initial_orbit(View::Grass, terrain);
    let up = land.focus.normalize_or_zero();
    let up = if up.length_squared() > 0.5 {
        up
    } else {
        Vec3::Y
    };
    let radius = terrain.topology.radius as f32;
    let highest = terrain.elevations.iter().copied().fold(0.0, f64::max) as f32 * radius;
    let (base, _) = environment::settings::effective_layers(settings, highest);
    let altitude = if view == View::Clouds {
        base + settings.cloud_thickness * 0.45
    } else {
        (land.focus.length() - 1.0) * radius + 1.7
    };
    let eye = up * (1.0 + altitude / radius);
    let sun = settings.sun_direction();
    let tangent = (sun - up * sun.dot(up))
        .try_normalize()
        .unwrap_or_else(|| up.any_orthonormal_vector());
    let forward = (tangent + up * 0.22).normalize();
    let frame = Quat::from_rotation_arc(Vec3::Y, up);
    let local_offset = frame.inverse() * -forward;
    let orbit = Orbit {
        focus: eye + forward * 0.04,
        frame,
        distance: 0.04,
        pitch: local_offset.y.asin(),
        yaw: local_offset.x.atan2(local_offset.z),
        minimum: 0.001,
        maximum: 0.5,
    };
    Some(orbit)
}

fn orbit_transform(orbit: &Orbit) -> Transform {
    Transform::from_translation(
        orbit.focus
            + orbit.frame
                * Vec3::new(
                    orbit.pitch.cos() * orbit.yaw.sin(),
                    orbit.pitch.sin(),
                    orbit.pitch.cos() * orbit.yaw.cos(),
                )
                * orbit.distance,
    )
    .looking_at(orbit.focus, orbit.frame * Vec3::Y)
}

fn controls(
    input: ControlsInput,
    mut scene: ResMut<Scene>,
    mut cameras: Query<(&mut Orbit, &mut Transform)>,
    mut refresh: ResMut<panel::Refresh>,
    mut exit: MessageWriter<AppExit>,
    explorer: Res<explore::Explorer>,
) {
    let keyboard = !input.wants.wants_any_keyboard_input();
    let pointer = !input.wants.wants_any_pointer_input();
    if keyboard
        && !explorer.navigating()
        && !input.keys.just_pressed(KeyCode::KeyF)
        && input.keys.just_pressed(KeyCode::Escape)
    {
        exit.write(AppExit::Success);
    }
    if keyboard && !explorer.navigating() && input.keys.just_pressed(KeyCode::KeyW) {
        scene.wireframe = !scene.wireframe;
    }
    if keyboard && !explorer.navigating() && input.keys.just_pressed(KeyCode::KeyS) {
        scene.smooth = !scene.smooth;
        refresh.terrain = true;
    }
    if keyboard && input.keys.just_pressed(KeyCode::KeyB) {
        scene.bed = if scene.bed == BedView::Carved {
            BedView::Original
        } else {
            BedView::Carved
        };
        refresh.terrain = true;
    }
    if keyboard && input.keys.just_pressed(KeyCode::KeyO) {
        scene.no_ocean = !scene.no_ocean;
    }
    if keyboard && input.keys.just_pressed(KeyCode::KeyR) {
        scene.river_display = if scene.river_display == RiverDisplay::Show {
            RiverDisplay::Hide
        } else {
            RiverDisplay::Show
        };
    }
    for (mut orbit, mut transform) in &mut cameras {
        if explorer.navigating() {
            continue;
        }
        if keyboard && input.keys.just_pressed(KeyCode::Home) {
            *orbit = input.initial_view.0;
        }
        if pointer
            && (input.buttons.pressed(MouseButton::Left)
                || input.buttons.pressed(MouseButton::Right))
            && !input.buttons.just_pressed(MouseButton::Left)
            && !input.buttons.just_pressed(MouseButton::Right)
        {
            orbit.yaw -= input.motion.delta.x * 0.005;
            orbit.pitch = (orbit.pitch + input.motion.delta.y * 0.005).clamp(-1.5, 1.5);
        }
        if pointer {
            let sensitivity = if input.scroll.unit == MouseScrollUnit::Line {
                0.12
            } else {
                0.002
            };
            orbit.distance = (orbit.distance * (-input.scroll.delta.y * sensitivity).exp())
                .clamp(orbit.minimum, orbit.maximum);
        }
        *transform = orbit_transform(&orbit);
    }
}

fn refresh_scene(mut refresh: ResMut<panel::Refresh>, mut chunks: ResMut<streaming::ChunkWorld>) {
    if refresh.terrain || refresh.water {
        chunks.rebuild = true;
        refresh.terrain = false;
        refresh.water = false;
    }
}

fn update_edges(
    mut commands: Commands,
    scene: Res<Scene>,
    terrain: Query<(Entity, Has<Wireframe>), With<TerrainChunk>>,
) {
    // Render the same entity/mesh as the terrain, so its selected LOD, loading
    // fallback and visibility automatically apply to the edge pass as well.
    for (entity, enabled) in &terrain {
        if scene.wireframe && !enabled {
            commands.entity(entity).insert(Wireframe);
        } else if !scene.wireframe && enabled {
            commands.entity(entity).remove::<Wireframe>();
        }
    }
}

#[cfg(test)]
mod mountain_view_tests {
    use super::*;
    #[test]
    fn crater_inspection_requires_a_dry_floor_and_returns_none_for_submerged_impacts() {
        let mut terrain = planet_rs::generate_terrain(
            planet_rs::PlanetOptions {
                vertex_count: 128,
                ..default()
            },
            planet_rs::TerrainOptions {
                relief: 0.0,
                land_bias: 0.2,
                impacts: planet_rs::ImpactOptions {
                    enabled: true,
                    ..default()
                },
                refinement_passes: 1,
                river_refinement_passes: 0,
                hydraulic_passes: 0,
                thermal_passes: 0,
                smoothing_passes: 0,
                connect_seas: false,
                ..default()
            },
        )
        .unwrap();
        let orbit = geology_orbit(View::Craters, &terrain, planet_rs::DVec3::Y).unwrap();
        assert!(orbit.focus.length() > 1.01);
        assert!(
            terrain
                .impact_craters
                .iter()
                .any(|c| surface::vector(c.centre).dot(orbit.focus.normalize()) > 0.99999)
        );
        terrain.elevations.fill(-0.1);
        assert!(geology_orbit(View::Craters, &terrain, planet_rs::DVec3::Y).is_none());
        assert!(geology_orbit(View::Front, &terrain, planet_rs::DVec3::Y).is_none());
    }

    #[test]
    fn inspection_chooses_a_peak_lit_by_the_actual_sun_and_handles_a_water_world() {
        let mut terrain = planet_rs::generate_terrain(
            planet_rs::PlanetOptions {
                vertex_count: 32,
                ..default()
            },
            planet_rs::TerrainOptions {
                relief: 0.0,
                land_bias: -0.1,
                hydraulic_passes: 0,
                thermal_passes: 0,
                refinement_passes: 0,
                river_refinement_passes: 0,
                smoothing_passes: 0,
                connect_seas: false,
                ..default()
            },
        )
        .unwrap();
        let points = &terrain.topology.directions;
        let positive = (0..points.len())
            .max_by(|&a, &b| points[a].x.total_cmp(&points[b].x))
            .unwrap();
        let negative = (0..points.len())
            .min_by(|&a, &b| points[a].x.total_cmp(&points[b].x))
            .unwrap();
        terrain.elevations[positive] = 0.06;
        terrain.elevations[negative] = 0.08;
        let a = mountain_orbit(&terrain, planet_rs::DVec3::X).unwrap();
        let b = mountain_orbit(&terrain, -planet_rs::DVec3::X).unwrap();
        assert!(
            a.focus
                .distance(surface::vector(terrain.normalized_position(positive)))
                < 1.0e-6
        );
        assert!(
            b.focus
                .distance(surface::vector(terrain.normalized_position(negative)))
                < 1.0e-6
        );
        terrain.elevations.fill(-0.1);
        assert!(mountain_orbit(&terrain, planet_rs::DVec3::X).is_none());
    }
}
