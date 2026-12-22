//! Debug draw modes (F7 cycles them, `ATLAS_DRAW` starts in one): the
//! terrain and the foliage as they are, as flat per-triangle colours, or as
//! wireframe alone.
//!
//! - **Faces**: every drawn triangle in its own colour, hashed from its ID:
//!   the primitive index within its mesh (`@builtin(primitive_index)`,
//!   wgpu's `SHADER_PRIMITIVE_INDEX`) with, for terrain, its provoking
//!   vertex's position (a node's parts share a transform, so the mesh's
//!   instance alone would colour parts alike), for trees and cards the
//!   node's translation. Stable from frame to frame: no batching order in it.
//!   Lit only by a fixed sun term, unfogged, so neighbours stay distinct.
//! - **Wire**: the same pipelines rasterise lines (`PolygonMode::Line`,
//!   `POLYGON_MODE_LINE`), both faces, so every edge of every drawn
//!   triangle shows, near and far, fogged like the terrain. The prepasses
//!   (depth, shadows) write nothing, so no hidden surface's depth hides a
//!   line: the faces are not drawn at all, the clear colour shows between.
//!
//! The mode is the materials' pipeline key (`bind_group_data`): changing
//! it re-specialises their pipelines, and [`DrawMode::Normal`] gives the
//! pipelines exactly as without this module. Nothing touches the terrain
//! entities' `Visibility` or `RenderLayers` (the culling's).
//!
//! Bevy's `WireframePlugin` isn't used: it adds a render pass and per-entity
//! work every frame even while off, draws the mesh's stored positions (no
//! wind on trees, cards collapsed to their roots: they are expanded in their
//! vertex shader) and tests against the depth the surfaces' prepass wrote,
//! so only the edges of the nearest surface would show.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use bevy::{
    asset::UntypedAssetId,
    prelude::*,
    render::{
        render_resource::{ColorWrites, PolygonMode, RenderPipelineDescriptor, ShaderDefVal, WgpuFeatures},
        renderer::RenderDevice,
        view::RenderLayers,
    },
};

use crate::{
    dev::config::config,
    render::{
        foliage::{impostors::CardMaterial, trees::TreeMaterial},
        terrain::material::TerrainMaterial,
        MainCamera,
    },
    terrain::stream::TerrainLod,
};

/// How terrain and foliage are drawn.
#[derive(Resource, Reflect, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DrawMode {
    /// Textured and lit, as the game is.
    #[default]
    Normal,
    /// Each triangle a flat colour of its own.
    Faces,
    /// Edges only, the faces transparent.
    Wire,
    /// No meshes at all: only debug lines (F4's) and the sky.
    Off,
}

/// The render layer debug lines are on beside the usual one: with the meshes off
/// the camera sees only this.
pub const LINES_LAYER: usize = 2;

/// The device can tell triangles apart in the fragment shader.
static PRIMITIVE_INDEX: AtomicBool = AtomicBool::new(false);
/// The device can rasterise triangles as lines.
static POLYGON_LINE: AtomicBool = AtomicBool::new(false);

impl DrawMode {
    /// The mode by its `ATLAS_DRAW` name: `faces`, `wire` (or `normal`).
    pub fn parse(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "normal" | "" => Some(Self::Normal),
            "faces" | "face" => Some(Self::Faces),
            "wire" | "wireframe" => Some(Self::Wire),
            "off" | "none" => Some(Self::Off),
            _ => None,
        }
    }

    /// The name the HUD shows.
    pub fn name(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Faces => "faces",
            Self::Wire => "wire",
            Self::Off => "off",
        }
    }

    /// Whether the device can draw this mode (wire needs line rasterising).
    pub fn supported(self) -> bool {
        self != Self::Wire || POLYGON_LINE.load(Relaxed)
    }

    /// The next mode for F7, past one the device can't draw.
    pub fn next(self) -> Self {
        let next = match self {
            Self::Normal => Self::Faces,
            Self::Faces => Self::Wire,
            Self::Wire => Self::Off,
            Self::Off => Self::Normal,
        };
        if next == Self::Wire && !POLYGON_LINE.load(Relaxed) {
            return Self::Off;
        }
        next
    }

    /// `ATLAS_DRAW`, else normal.
    pub fn from_config() -> Self {
        let Some(name) = config().draw.as_deref() else { return Self::Normal };
        DrawMode::parse(name).unwrap_or_else(|| {
            warn!("ATLAS_DRAW={name}: not a draw mode (faces, wire)");
            Self::Normal
        })
    }
}

/// Startup: the immediate debug lines are seen with the meshes off too.
pub(crate) fn lines_everywhere(mut store: ResMut<GizmoConfigStore>) {
    let (config, _) = store.config_mut::<DefaultGizmoConfigGroup>();
    config.render_layers = RenderLayers::from_layers(&[0, LINES_LAYER]);
    config.depth_bias = -1.0;
}

/// Startup: what the device supports (Bevy turns on every feature the
/// adapter has, `WgpuSettingsPriority::Functionality`; asking for these
/// explicitly would refuse to start on a device without them).
pub(crate) fn read_features(device: Res<RenderDevice>, mut mode: ResMut<DrawMode>) {
    let features = device.features();
    PRIMITIVE_INDEX.store(features.contains(WgpuFeatures::SHADER_PRIMITIVE_INDEX), Relaxed);
    POLYGON_LINE.store(features.contains(WgpuFeatures::POLYGON_MODE_LINE), Relaxed);
    if !features.contains(WgpuFeatures::SHADER_PRIMITIVE_INDEX) {
        warn!("draw modes: no SHADER_PRIMITIVE_INDEX; face colours go by vertex, not by triangle");
    }
    if *mode == DrawMode::Wire && !POLYGON_LINE.load(Relaxed) {
        warn!("draw modes: no POLYGON_MODE_LINE; no wireframe");
        *mode = DrawMode::Normal;
    }
}

/// F7: normal → faces → wire → off → normal.
pub(crate) fn cycle_draw_mode(keys: Res<ButtonInput<KeyCode>>, mut mode: ResMut<DrawMode>) {
    if keys.just_pressed(KeyCode::F7) {
        *mode = mode.next();
        info!("draw mode: {}", mode.name());
    }
}

/// Puts the mode into the terrain, tree and card materials whenever it or
/// they change (a load can make new ones); with the meshes off, the camera on the
/// debug lines' layer alone.
pub(crate) fn apply_draw_mode(
    mode: Res<DrawMode>,
    lod: Res<TerrainLod>,
    mut terrain: ResMut<Assets<TerrainMaterial>>,
    mut trees: ResMut<Assets<TreeMaterial>>,
    mut cards: ResMut<Assets<CardMaterial>>,
    camera: Query<Entity, MainCamera>,
    mut commands: Commands,
    mut applied: Local<Option<(DrawMode, [UntypedAssetId; 3])>>,
) {
    let ids = [lod.material.id().untyped(), lod.tree_material.id().untyped(), lod.card_material.id().untyped()];
    if *applied == Some((*mode, ids)) {
        return;
    }
    *applied = Some((*mode, ids));
    for e in &camera {
        if *mode == DrawMode::Off {
            commands.entity(e).insert(RenderLayers::layer(LINES_LAYER));
        } else {
            commands.entity(e).remove::<RenderLayers>();
        }
    }
    // Not drawn, the materials are left as they are.
    if *mode == DrawMode::Off {
        return;
    }
    // Written only where it differs: a written material is prepared again.
    if terrain.get(&lod.material).is_some_and(|m| m.extension.draw != *mode) {
        terrain.get_mut(&lod.material).unwrap().extension.draw = *mode;
    }
    if trees.get(&lod.tree_material).is_some_and(|m| m.extension.draw != *mode) {
        trees.get_mut(&lod.tree_material).unwrap().extension.draw = *mode;
    }
    if cards.get(&lod.card_material).is_some_and(|m| m.extension.draw != *mode) {
        cards.get_mut(&lod.card_material).unwrap().extension.draw = *mode;
    }
}

/// A material's pipeline in `mode` (call from `MaterialExtension::specialize`
/// with the key's `bind_group_data`). Normal changes nothing; faces sets
/// `DRAW_FACES` (and `FACE_PRIMITIVE_INDEX` where the device has it) in the
/// main pass; wire sets `DRAW_WIRE` there and draws lines, both faces, and
/// makes the prepasses write nothing.
pub(crate) fn specialize(mode: DrawMode, descriptor: &mut RenderPipelineDescriptor) {
    let prepass = descriptor.vertex.shader_defs.iter().any(|d| matches!(d, ShaderDefVal::Bool(n, true) if n == "PREPASS_PIPELINE"));
    let def = match (mode, prepass) {
        (DrawMode::Normal | DrawMode::Off, _) | (DrawMode::Faces, true) => return,
        (DrawMode::Wire, true) => {
            if let Some(depth) = descriptor.depth_stencil.as_mut() {
                depth.depth_write_enabled = false;
            }
            if let Some(f) = descriptor.fragment.as_mut() {
                for target in f.targets.iter_mut().flatten() {
                    target.write_mask = ColorWrites::empty();
                }
            }
            return;
        }
        (DrawMode::Faces, false) => "DRAW_FACES",
        (DrawMode::Wire, false) => {
            descriptor.primitive.polygon_mode = PolygonMode::Line;
            descriptor.primitive.cull_mode = None;
            "DRAW_WIRE"
        }
    };
    let primitive = mode == DrawMode::Faces && PRIMITIVE_INDEX.load(Relaxed);
    let mut defs = vec![&mut descriptor.vertex.shader_defs];
    if let Some(f) = descriptor.fragment.as_mut() {
        defs.push(&mut f.shader_defs);
    }
    for d in defs {
        d.push(def.into());
        if primitive {
            d.push("FACE_PRIMITIVE_INDEX".into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_parse_by_name_and_cycle() {
        assert_eq!(DrawMode::parse("faces"), Some(DrawMode::Faces));
        assert_eq!(DrawMode::parse(" Wire "), Some(DrawMode::Wire));
        assert_eq!(DrawMode::parse("normal"), Some(DrawMode::Normal));
        assert_eq!(DrawMode::parse("x"), None);
        POLYGON_LINE.store(true, Relaxed);
        assert_eq!(DrawMode::parse("off"), Some(DrawMode::Off));
        assert_eq!(DrawMode::Normal.next().next().next().next(), DrawMode::Normal);
        assert_eq!(DrawMode::Faces.next(), DrawMode::Wire);
    }
}
