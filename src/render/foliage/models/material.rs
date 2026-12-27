//! The model meshes and their one material (`models.wesl`), made at start-up.

use bevy::{
    asset::RenderAssetUsages,
    mesh::{Indices, MeshVertexAttribute, MeshVertexBufferLayoutRef, PrimitiveTopology, VertexAttributeValues},
    pbr::{ExtendedMaterial, MaterialExtension, MaterialExtensionKey, MaterialExtensionPipeline},
    prelude::*,
    render::render_resource::{AsBindGroup, RenderPipelineDescriptor, SpecializedMeshPipelineError, VertexFormat},
    shader::ShaderRef,
    transform::TransformSystems,
};

use super::{
    instances::{grow, pass_on},
    library::{library, Shape},
    textures,
};
use crate::render::{draw::DrawMode, foliage::trees::tree_fade};

/// The normal, 8 bits a part.
const ATTRIBUTE_MODEL_NORMAL: MeshVertexAttribute = MeshVertexAttribute::new("ModelNormal", 988_540_301, VertexFormat::Snorm8x4);
/// The picture's layer, the sway, the occlusion, the flags.
const ATTRIBUTE_MODEL_DATA: MeshVertexAttribute = MeshVertexAttribute::new("ModelData", 988_540_302, VertexFormat::Unorm8x4);

pub type ModelMaterial = ExtendedMaterial<StandardMaterial, ModelExtension>;

/// The extension half of [`ModelMaterial`].
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
#[bind_group_data(DrawMode)]
pub struct ModelExtension {
    #[texture(100, dimension = "2d_array")]
    #[sampler(101)]
    pub textures: Handle<Image>,
    /// x: the wind's strength (0 in scripted runs); y: seconds a crossfade takes; zw unused.
    #[uniform(102)]
    pub params: Vec4,
    /// The debug draw mode (`render/draw.rs`): the pipeline key.
    pub draw: DrawMode,
}

impl From<&ModelExtension> for DrawMode {
    fn from(m: &ModelExtension) -> Self {
        m.draw
    }
}

impl MaterialExtension for ModelExtension {
    fn vertex_shader() -> ShaderRef {
        "shaders/foliage/models.wesl".into()
    }

    fn fragment_shader() -> ShaderRef {
        "shaders/foliage/models.wesl".into()
    }

    fn prepass_vertex_shader() -> ShaderRef {
        "shaders/foliage/models.wesl".into()
    }

    fn prepass_fragment_shader() -> ShaderRef {
        "shaders/foliage/models.wesl".into()
    }

    /// Every pass reads the packed vertex with the shader's own vertex stage.
    fn specialize(
        _pipeline: &MaterialExtensionPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        key: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        // Leaf cards are seen from both sides.
        descriptor.primitive.cull_mode = None;
        crate::render::draw::specialize(key.bind_group_data, descriptor);
        descriptor.vertex.buffers = vec![layout.0.get_layout(&[
            Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
            ATTRIBUTE_MODEL_NORMAL.at_shader_location(1),
            Mesh::ATTRIBUTE_UV_0.at_shader_location(2),
            ATTRIBUTE_MODEL_DATA.at_shader_location(3),
        ])?];
        let mut defs = vec![&mut descriptor.vertex.shader_defs];
        if let Some(f) = descriptor.fragment.as_mut() {
            defs.push(&mut f.shader_defs);
        }
        for d in defs {
            d.push("VERTEX_UVS_A".into());
            d.push("VERTEX_UVS_B".into());
            d.push("VERTEX_COLORS".into());
        }
        Ok(())
    }
}

fn mesh(shape: &Shape) -> Mesh {
    let v = &shape.vertices;
    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD);
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, v.iter().map(|v| v.position.to_array()).collect::<Vec<_>>());
    mesh.insert_attribute(ATTRIBUTE_MODEL_NORMAL, VertexAttributeValues::Snorm8x4(v.iter().map(|v| [v.normal[0], v.normal[1], v.normal[2], 0]).collect()));
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, v.iter().map(|v| v.uv.to_array()).collect::<Vec<_>>());
    mesh.insert_attribute(ATTRIBUTE_MODEL_DATA, VertexAttributeValues::Unorm8x4(v.iter().map(|v| [v.layer, v.sway, v.ao, v.flags]).collect()));
    mesh.insert_indices(Indices::U16(shape.indices.clone()));
    mesh
}

/// What every tree is drawn with: the meshes by model (full, middle) and the material.
#[derive(Resource)]
pub struct TreeModels {
    pub meshes: Vec<[Handle<Mesh>; 2]>,
    pub material: Handle<ModelMaterial>,
}

fn load(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut images: ResMut<Assets<Image>>, mut materials: ResMut<Assets<ModelMaterial>>) {
    let library = library();
    let material = materials.add(ExtendedMaterial {
        base: StandardMaterial {
            perceptual_roughness: 0.9,
            reflectance: 0.15,
            unlit: !crate::render::light::lit(),
            // Its discard must run in the prepasses too.
            alpha_mode: AlphaMode::Mask(0.5),
            ..default()
        },
        extension: ModelExtension {
            textures: images.add(textures::array(library)),
            params: Vec4::new(if crate::dev::config::config().scripted() { 0.0 } else { 1.0 }, tree_fade(), 0.0, 0.0),
            draw: DrawMode::Normal,
        },
    });
    let meshes = library.models.iter().map(|m| [meshes.add(mesh(&m.full)), meshes.add(mesh(&m.middle))]).collect();
    commands.insert_resource(TreeModels { meshes, material });
}

/// The draw mode into the material, written only where it differs (`render/draw.rs` does the
/// same for the others).
fn apply_draw_mode(mode: Res<DrawMode>, models: Res<TreeModels>, mut materials: ResMut<Assets<ModelMaterial>>) {
    if *mode != DrawMode::Off && materials.get(&models.material).is_some_and(|m| m.extension.draw != *mode) {
        materials.get_mut(&models.material).unwrap().extension.draw = *mode;
    }
}

pub struct ModelsPlugin;

impl Plugin for ModelsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(MaterialPlugin::<ModelMaterial>::default())
            .add_systems(Startup, load)
            .add_systems(Update, apply_draw_mode.run_if(resource_exists::<TreeModels>))
            // After every system that places groups, before their children's places are
            // worked out.
            .add_systems(PostUpdate, (grow, pass_on).chain().before(TransformSystems::Propagate));
    }
}
