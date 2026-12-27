//! Experiment (branch experiment/ps2-look): the camera's side of the look
//! switches, set once when the camera appears. `--experiment`:
//! `notonemap`, `haze`, `night`, `grade` (sky), `lines540`, `lines480`.

use bevy::{
    core_pipeline::tonemapping::Tonemapping,
    pbr::{DistanceFog, FogFalloff},
    prelude::*,
    render::{
        camera::RenderTarget,
        render_resource::{TextureFormat, TextureUsages},
        view::RenderLayers,
    },
    image::ImageSampler,
};

use crate::{app::FOG, dev::exp, render::MainCamera};

/// The layer the upscaled picture is on: nothing else is.
const SCREEN_LAYER: usize = 9;

/// `look_grade` of `look.wgsl`.
fn graded(c: Color) -> Color {
    let c = c.to_linear();
    let c = Vec3::new(c.red, c.green, c.blue);
    let l = c.dot(Vec3::new(0.2126, 0.7152, 0.0722));
    let mut c = Vec3::splat(l).lerp(c, 0.68);
    let t = ((l - 0.03) / 0.37).clamp(0.0, 1.0);
    c *= Vec3::new(0.94, 0.98, 1.0).lerp(Vec3::new(1.08, 1.0, 0.82), t * t * (3.0 - 2.0 * t));
    let c = c.max(Vec3::ZERO).powf(1.12) * 0.92 + Vec3::new(0.0024, 0.0032, 0.0056);
    Color::linear_rgb(c.x, c.y, c.z)
}

pub(crate) fn apply(
    mut commands: Commands,
    mut cameras: Query<(Entity, &mut Camera, &mut DistanceFog), (MainCamera, Added<Camera3d>)>,
    mut clear: ResMut<ClearColor>,
    mut images: ResMut<Assets<Image>>,
    window: Query<&Window>,
) {
    let Ok((entity, mut camera, mut fog)) = cameras.single_mut() else { return };
    if exp("notonemap") {
        commands.entity(entity).insert(Tonemapping::None);
    }
    let mut sky = FOG.0;
    if exp("haze") {
        sky = Color::srgb_u8(0x74, 0x90, 0x84);
        fog.falloff = FogFalloff::ExponentialSquared { density: 0.0024 };
    }
    if exp("night") {
        sky = Color::srgb_u8(0x1a, 0x16, 0x40);
        fog.falloff = FogFalloff::ExponentialSquared { density: 0.0035 };
    }
    fog.color = sky;
    clear.0 = if exp("grade") { graded(sky) } else { sky };

    let lines = if exp("lines540") { 540 } else if exp("lines480") { 480 } else { return };
    let Ok(window) = window.single() else { return };
    let (w, h) = (window.physical_width(), window.physical_height());
    let size = UVec2::new((lines * w + h / 2) / h, lines);
    let mut image = Image::new_target_texture(size.x, size.y, TextureFormat::Bgra8UnormSrgb);
    image.texture_descriptor.usage |= TextureUsages::RENDER_ATTACHMENT;
    image.sampler = ImageSampler::nearest();
    let image = images.add(image);
    camera.target = RenderTarget::Image(image.clone().into());
    let mut sprite = Sprite::from_image(image);
    sprite.custom_size = Some(window.size());
    commands.spawn((sprite, RenderLayers::layer(SCREEN_LAYER)));
    commands.spawn((Camera2d, Camera { order: 1, ..default() }, Msaa::Off, IsDefaultUiCamera, RenderLayers::layer(SCREEN_LAYER)));
}
