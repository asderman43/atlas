// The world's light, for terrain, trees and cards alike (`docs/plans/graphics/lighting.md`):
// multipliers of a texel in linear light, worked out here and nowhere else, so a tree has the
// brightness of the ground it stands on, as a mesh and as a card. Then the haze.

import bevy_pbr::render::{
    mesh_view_bindings::{fog, view},
    pbr_functions::apply_fog,
};
@if(TONEMAP_IN_SHADER)
import bevy_core_pipeline::tonemapping::screen_space_dither;
@if(TONEMAP_IN_SHADER && TERRAIN_LIT)
import bevy_core_pipeline::tonemapping::tone_mapping;
@if(TONEMAP_IN_SHADER)
import bevy_render::maths::powsafe;

// White in the shade is blue, in the sun warm; torch light is orange, and reads as itself where
// there is no other.
const SUN_COLOUR: vec3<f32> = vec3(1.15, 0.95, 0.55);
const SHADE_COLOUR: vec3<f32> = vec3(0.55, 0.62, 0.80);
const TORCH_COLOUR: vec3<f32> = vec3(1.30, 0.80, 0.42);
// `atlas_world::sun::SUN_DIR` (a test compares them).
const SUN_DIR: vec3<f32> = vec3(-0.57735026, 0.57735026, 0.57735026);

// Daylight on a surface facing `n` (of length 1): the shade by the sky light `sky` (no floor: no
// sky, black), the sun by how much of it gets there and how the surface faces it.
fn daylight(n: vec3<f32>, sun: f32, sky: f32) -> vec3<f32> {
    return SHADE_COLOUR * sky + SUN_COLOUR * (sun * max(dot(n, SUN_DIR), 0.0));
}

// A colour in the fog, on the screen (Bevy's `main_pass_post_lighting_processing`). No tone
// mapping but with the old light (`TERRAIN_LIT`): the screen shows the texture times the light.
fn finish(colour: vec3<f32>, world: vec3<f32>, position: vec4<f32>) -> vec4<f32> {
    var out = vec4(colour, 1.0);
    @if(DISTANCE_FOG)
    out = apply_fog(fog, out, world, view.world_position, position.xy);
    @if(TONEMAP_IN_SHADER && TERRAIN_LIT)
    out = tone_mapping(out, view.color_grading);
    @if(TONEMAP_IN_SHADER && DEBAND_DITHER)
    out = vec4(powsafe(powsafe(out.rgb, 1.0 / 2.2) + screen_space_dither(position.xy), 2.2), out.a);
    return out;
}
