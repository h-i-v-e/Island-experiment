//! Interactive and offscreen views of the same seeded crew used by the Bevy runtime.
#![allow(clippy::needless_pass_by_value)]

#[path = "studio/capture.rs"]
mod capture;
#[path = "studio/controls.rs"]
mod controls;

use std::{env, ffi::OsString, path::PathBuf};

use bevy::{
    camera::RenderTarget,
    input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollUnit},
    light::GlobalAmbientLight,
    prelude::*,
    render::RenderPlugin,
    window::{ExitCondition, WindowResolution},
    winit::WinitPlugin,
};
use island_sailor::runtime::{Sailor, SailorLod, SailorPlugin};

const HELP: &str = "Sailor Studio\n\nUsage: sailor-studio [--seed <u64>] [--id <u64>] [--face | --figure | --crew] [--lod auto|near|far] [--distance <metres>] [--screenshot <file.png>]\n\nRight-drag to orbit, scroll to move the camera and press L to compare levels of detail. Camera distance is measured from the centre of the lineup at ground level.";
const DEFAULT_DISTANCE: f32 = 6.0;
const MIN_DISTANCE: f32 = 0.40;
const MAX_DISTANCE: f32 = 250.0;
const DEFAULT_PITCH: f32 = 0.065;
const BACKDROP: Color = Color::srgb(0.37, 0.46, 0.47);

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum View {
    #[default]
    Face,
    Figure,
    Crew,
}

#[derive(Resource)]
struct ViewState {
    world_seed: u64,
    id: u64,
    mode: View,
    lod: SailorLod,
}

impl ViewState {
    fn count(&self) -> usize {
        if self.mode == View::Crew { 3 } else { 1 }
    }

    fn reroll_seed(&mut self) {
        self.world_seed = self.world_seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    }
}

#[derive(Resource)]
struct CameraDistance(f32);

struct Options {
    view: ViewState,
    distance: CameraDistance,
    screenshot: Option<PathBuf>,
}

fn unsigned(value: Option<OsString>, option: &str) -> Result<u64, String> {
    value
        .as_ref()
        .and_then(|v| v.to_str()?.parse().ok())
        .ok_or_else(|| format!("{option} requires an unsigned 64-bit number"))
}

fn parse_options() -> Result<Option<Options>, String> {
    let mut options = Options {
        view: ViewState {
            world_seed: 2098,
            id: 1,
            mode: View::Face,
            lod: SailorLod::Auto,
        },
        distance: CameraDistance(DEFAULT_DISTANCE),
        screenshot: None,
    };
    let mut args = env::args_os().skip(1);
    while let Some(flag) = args.next() {
        match flag.to_str() {
            Some("--seed") => options.view.world_seed = unsigned(args.next(), "--seed")?,
            Some("--id") => options.view.id = unsigned(args.next(), "--id")?,
            Some("--crew") => options.view.mode = View::Crew,
            Some("--figure") => options.view.mode = View::Figure,
            Some("--face") => options.view.mode = View::Face,
            Some("--lod") => {
                options.view.lod = match args.next().as_deref().and_then(|s| s.to_str()) {
                    Some("auto") => SailorLod::Auto,
                    Some("near") => SailorLod::Near,
                    Some("far") => SailorLod::Far,
                    _ => return Err("--lod requires auto, near or far".into()),
                };
            }
            Some("--distance") => {
                options.distance.0 = args
                    .next()
                    .and_then(|s| s.to_str()?.parse::<f32>().ok())
                    .filter(|value| (MIN_DISTANCE..=MAX_DISTANCE).contains(value))
                    .ok_or_else(|| {
                        format!("--distance requires {MIN_DISTANCE} to {MAX_DISTANCE} metres")
                    })?;
            }
            Some("--screenshot") => {
                let path = PathBuf::from(args.next().ok_or("--screenshot requires a PNG path")?);
                if !path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
                {
                    return Err("--screenshot requires a .png filename".into());
                }
                options.screenshot = Some(path);
            }
            Some("--help" | "-h") => return Ok(None),
            _ => return Err(format!("Unknown option {}", flag.to_string_lossy())),
        }
    }
    Ok(Some(options))
}

fn main() -> AppExit {
    match parse_options() {
        Ok(Some(options)) => run(options),
        Ok(None) => {
            println!("{HELP}");
            AppExit::Success
        }
        Err(message) => {
            eprintln!("{message}\n\n{HELP}");
            AppExit::error()
        }
    }
}

fn run(options: Options) -> AppExit {
    let mut app = App::new();
    let offscreen = options.screenshot.is_some();
    let mut plugins = DefaultPlugins.set(WindowPlugin {
        primary_window: (!offscreen).then(|| Window {
            title: "Sailor Studio".into(),
            resolution: WindowResolution::new(1280, 800),
            ..default()
        }),
        exit_condition: if offscreen {
            ExitCondition::DontExit
        } else {
            ExitCondition::OnAllClosed
        },
        ..default()
    });
    if offscreen {
        plugins = plugins.disable::<WinitPlugin>().set(RenderPlugin {
            synchronous_pipeline_compilation: true,
            ..default()
        });
    }
    app.add_plugins((plugins, SailorPlugin))
        .insert_resource(options.view)
        .insert_resource(options.distance)
        .insert_resource(ClearColor(BACKDROP))
        .insert_resource(GlobalAmbientLight {
            color: Color::srgb(0.90, 0.94, 1.0),
            brightness: 515.0,
            ..default()
        })
        .add_systems(Startup, studio)
        .add_systems(
            Update,
            (lineup.run_if(resource_changed::<ViewState>), camera),
        );
    if let Some(path) = options.screenshot {
        capture::install(&mut app, path);
    } else {
        controls::install(&mut app);
    }
    app.run()
}

#[derive(Component)]
struct Berth(usize);

fn lineup(
    mut commands: Commands,
    state: Res<ViewState>,
    mut sailors: Query<(Entity, &Berth, &mut Sailor, &mut SailorLod, &mut Transform)>,
) {
    let count = state.count();
    let mut occupied = [false; 3];
    let identity = |slot: usize| Sailor {
        world_seed: state.world_seed,
        id: state.id.wrapping_add(slot as u64),
    };
    let position = |slot: usize| {
        if state.mode == View::Crew {
            [-2.0, 0.0, 2.0][slot]
        } else {
            0.0
        }
    };
    for (entity, berth, mut sailor, mut lod, mut transform) in &mut sailors {
        let slot = berth.0;
        if slot >= count {
            commands.entity(entity).despawn();
        } else {
            occupied[slot] = true;
            sailor.set_if_neq(identity(slot));
            lod.set_if_neq(state.lod);
            transform.translation.x = position(slot);
        }
    }
    for (slot, used) in occupied[..count].iter().enumerate() {
        if !used {
            commands.spawn((
                Berth(slot),
                identity(slot),
                state.lod,
                Transform::from_xyz(position(slot), 0., 0.),
            ));
        }
    }
}

#[derive(Component, Default)]
struct StudioCamera {
    view: Option<View>,
    yaw: f32,
    pitch: f32,
}

fn studio(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    capture: Option<Res<capture::Capture>>,
) {
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(150.0, 150.0))),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::srgb(0.32, 0.37, 0.37),
            perceptual_roughness: 1.0,
            ..default()
        })),
        Transform::from_xyz(0.0, -0.002, 0.0),
    ));
    for (position, colour, lux, shadow) in [
        (
            Vec3::new(-3.7, 5.8, 4.5),
            Color::srgb(1.0, 0.94, 0.83),
            6800.,
            true,
        ),
        (
            Vec3::new(1.8, -0.45, 4.6),
            Color::srgb(0.87, 0.92, 1.0),
            3800.,
            false,
        ),
        (
            Vec3::new(2., 3.7, -4.),
            Color::srgb(1.0, 0.91, 0.76),
            4300.,
            false,
        ),
    ] {
        commands.spawn((
            DirectionalLight {
                color: colour,
                illuminance: lux,
                shadow_maps_enabled: shadow,
                ..default()
            },
            Transform::from_translation(position).looking_at(Vec3::ZERO, Vec3::Y),
        ));
    }
    let mut camera = commands.spawn((
        Camera3d::default(),
        Projection::Perspective(PerspectiveProjection::default()),
        DistanceFog {
            color: BACKDROP,
            directional_light_color: Color::NONE,
            ..default()
        },
        StudioCamera::default(),
    ));
    if let Some(capture) = capture {
        camera.insert(RenderTarget::Image(capture.image.clone().into()));
    }
}

/// Place the eye this many metres from the centre sailor's feet, including camera height.
fn eye_position(distance: f32, aim_height: f32, yaw: f32, pitch: f32) -> Vec3 {
    let eye_height = (aim_height + distance * pitch.sin()).clamp(0.08, distance * 0.985);
    let horizontal = (distance * distance - eye_height * eye_height).sqrt();
    Vec3::new(yaw.sin() * horizontal, eye_height, yaw.cos() * horizontal)
}

fn camera(
    state: Res<ViewState>,
    mut distance: ResMut<CameraDistance>,
    mouse: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    camera: Single<(
        &mut StudioCamera,
        &mut Transform,
        &mut Projection,
        &mut DistanceFog,
    )>,
) {
    let (mut orbit, mut transform, mut projection, mut fog) = camera.into_inner();
    let (mut target, width, height, heading) = match state.mode {
        View::Face => (Vec3::new(0., 1.61, 0.06), 0.56, 0.57, 0.16),
        View::Figure => (Vec3::Y * 0.91, 2.08, 2.36, 0.20),
        View::Crew => (Vec3::Y * 0.91, 6.30, 2.28, 0.06),
    };
    if orbit.view != Some(state.mode) {
        orbit.view = Some(state.mode);
        orbit.yaw = heading;
        orbit.pitch = DEFAULT_PITCH;
    }
    if mouse.pressed(MouseButton::Right) {
        orbit.yaw -= motion.delta.x * 0.006;
        orbit.pitch = (orbit.pitch + motion.delta.y * 0.005).clamp(-0.60, 1.05);
    }
    if scroll.delta.y != 0.0 {
        let sensitivity = match scroll.unit {
            MouseScrollUnit::Line => 0.12,
            MouseScrollUnit::Pixel => 0.002,
        };
        distance.0 =
            (distance.0 * (-scroll.delta.y * sensitivity).exp()).clamp(MIN_DISTANCE, MAX_DISTANCE);
    }

    // Hold each preset's lens fixed. Scrolling now moves through the same distance
    // bands as a game camera, while LOD overrides never move or reframe the model.
    let lens_distance =
        eye_position(DEFAULT_DISTANCE, target.y, heading, DEFAULT_PITCH).distance(target);
    if let Projection::Perspective(p) = &mut *projection {
        let framed_height = f32::max(height, width / p.aspect_ratio);
        p.fov = 2.0 * (framed_height * 0.5 / lens_distance).atan();
    }
    if state.mode == View::Face {
        let t = ((distance.0 - 8.0) / 12.0).clamp(0.0, 1.0);
        target.y -= 0.70 * t * t * (3.0 - 2.0 * t);
    }
    let eye = eye_position(distance.0, target.y, orbit.yaw, orbit.pitch);
    *transform = Transform::from_translation(eye).looking_at(target, Vec3::Y);
    fog.falloff = FogFalloff::Linear {
        start: distance.0 + 2.0,
        end: distance.0 + 20.0,
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orbit_keeps_the_requested_distance_from_the_sailors_feet() {
        for distance in [MIN_DISTANCE, DEFAULT_DISTANCE, 16.0, 20.0, MAX_DISTANCE] {
            for height in [0.91, 1.61] {
                for pitch in [-0.6, DEFAULT_PITCH, 1.05] {
                    let eye = eye_position(distance, height, 1.4, pitch);
                    assert!((eye.length() - distance).abs() < 0.0001);
                    assert!(eye.y > 0.0);
                }
            }
        }
    }
}
