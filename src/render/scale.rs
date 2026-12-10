//! Render scale: the 3D camera draws into an image of a fraction of the
//! window's pixels, which a 2D camera (also the HUD's) stretches over the
//! window, filtered. The laptop GPU can't fill 2560×1440 at 120 fps
//! (`docs/frame-pacing.md`); at 0.75 (56% of the pixels) it holds 120 with
//! room to spare. `ATLAS_RENDER_SCALE=1` draws straight to the window, one
//! camera, as before.

use bevy::{
    core_pipeline::contrast_adaptive_sharpening::ContrastAdaptiveSharpening,
    image::ImageSampler,
    prelude::*,
    render::{
        camera::RenderTarget,
        render_resource::{Extent3d, TextureDimension, TextureFormat, TextureUsages},
        view::RenderLayers,
    },
    window::PrimaryWindow,
};

use crate::render::MainCamera;

/// The layer only the stretching camera sees (its one sprite).
const LAYER: usize = 31;

/// The scaled image and what shows it, once made.
#[derive(Default)]
pub(crate) struct Scaled {
    image: Option<Handle<Image>>,
    sprite: Option<Entity>,
    size: UVec2,
}

/// Points the main camera at the scaled image (made the first time), and
/// keeps the image's size in step with the window's.
pub(crate) fn fit_render_scale(
    mut commands: Commands,
    mut state: Local<Scaled>,
    mut images: ResMut<Assets<Image>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut cameras: Query<&mut Camera, MainCamera>,
    mut sprites: Query<&mut Sprite>,
) {
    let scale = crate::dev::config::config().render_scale;
    let (Ok(window), Ok(mut camera)) = (windows.single(), cameras.single_mut()) else { return };
    let physical = window.physical_size();
    let size = (physical.as_vec2() * scale).round().as_uvec2().max(UVec2::ONE);
    if physical.min_element() == 0 || (size == state.size && state.image.is_some()) {
        return;
    }
    state.size = size;
    let extent = Extent3d { width: size.x, height: size.y, depth_or_array_layers: 1 };
    match &state.image {
        Some(handle) => {
            if let Some(image) = images.get_mut(handle) {
                image.resize(extent);
            }
        }
        None => {
            let mut image = Image::new_fill(extent, TextureDimension::D2, &[0; 4], TextureFormat::bevy_default(), default());
            image.texture_descriptor.usage = TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST | TextureUsages::RENDER_ATTACHMENT;
            image.sampler = ImageSampler::linear();
            let handle = images.add(image);
            camera.target = RenderTarget::Image(handle.clone().into());
            commands.spawn((
                Camera2d,
                Camera { order: 1, ..default() },
                Msaa::Off,
                IsDefaultUiCamera,
                RenderLayers::layer(LAYER),
                // Gives back some of the detail the stretch blurs.
                ContrastAdaptiveSharpening { enabled: true, sharpening_strength: 0.4, ..default() },
            ));
            // The sprite spans the window: the 2D camera's units are
            // logical pixels.
            let sprite = Sprite { custom_size: Some(window.size()), ..Sprite::from_image(handle.clone()) };
            state.sprite = Some(commands.spawn((sprite, RenderLayers::layer(LAYER))).id());
            state.image = Some(handle);
            return;
        }
    }
    if let Some(mut sprite) = state.sprite.and_then(|e| sprites.get_mut(e).ok()) {
        sprite.custom_size = Some(window.size());
    }
}
