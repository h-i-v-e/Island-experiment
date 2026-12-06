use super::ViewState;
use bevy::{
    app::ScheduleRunnerPlugin,
    image::ImageFormat,
    prelude::*,
    render::{
        render_resource::{TextureFormat, TextureUsages},
        view::screenshot::{Screenshot, ScreenshotCaptured},
    },
};
use island_sailor::runtime::SailorReady;
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[derive(Resource)]
pub(super) struct Capture {
    pub(super) image: Handle<Image>,
    path: PathBuf,
    started: Instant,
    ready_frames: u32,
    requested: bool,
}

pub(super) fn install(app: &mut App, path: PathBuf) {
    let mut image = Image::new_target_texture(1440, 900, TextureFormat::Rgba8UnormSrgb, None);
    image
        .texture_descriptor
        .usage
        .remove(TextureUsages::TEXTURE_BINDING);
    let image = app.world_mut().resource_mut::<Assets<Image>>().add(image);
    app.insert_resource(Capture {
        image,
        path,
        started: Instant::now(),
        ready_frames: 0,
        requested: false,
    })
    .add_plugins(ScheduleRunnerPlugin::run_loop(Duration::from_millis(12)))
    .add_systems(Update, request_capture);
}

fn request_capture(
    mut commands: Commands,
    state: Res<ViewState>,
    ready: Query<(), With<SailorReady>>,
    mut capture: ResMut<Capture>,
    mut exit: MessageWriter<AppExit>,
) {
    let ready_count = ready.iter().count();
    if capture.started.elapsed() > Duration::from_secs(90) {
        error!(
            "Screenshot timed out with {ready_count} of {} sailors ready: {}",
            state.count(),
            capture.path.display()
        );
        exit.write(AppExit::error());
        return;
    }
    if capture.requested || ready_count != state.count() {
        return;
    }
    // Allow morph weights, materials and shadows to reach the render world.
    capture.ready_frames += 1;
    if capture.ready_frames == 48 {
        commands
            .spawn(Screenshot::image(capture.image.clone()))
            .observe(write_capture);
        capture.requested = true;
    }
}

fn write_capture(
    event: On<ScreenshotCaptured>,
    capture: Res<Capture>,
    mut exit: MessageWriter<AppExit>,
) {
    match save_png(&event.image, &capture.path) {
        Ok(()) => {
            info!("Saved {}", capture.path.display());
            exit.write(AppExit::Success);
        }
        Err(error) => {
            error!("Could not save {}: {error}", capture.path.display());
            exit.write(AppExit::error());
        }
    }
}

fn save_png(image: &Image, path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(parent) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    let format = ImageFormat::Png
        .as_image_crate_format()
        .expect("PNG support is enabled");
    image
        .clone()
        .try_into_dynamic()?
        .into_rgb8()
        .save_with_format(path, format)?;
    Ok(())
}
