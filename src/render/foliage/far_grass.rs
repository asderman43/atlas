//! Experiment (`experiment/grass-far`): grass as alpha cut-out cards out to hundreds of units.
//!
//! Each node's records go into a slot of one storage buffer; a few template meshes of `n`
//! tufts are shared, and a node takes the smallest that holds what is wanted at its distance.
//! Switched by `--experiment newgrass` (with `gfar=N`, `gden=N`, `gmip`, `grings`).

use std::{
    collections::HashMap,
    sync::atomic::{AtomicU64, Ordering::Relaxed},
};

use bevy::{
    asset::RenderAssetUsages,
    image::{ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
    pbr::{MaterialPipeline, MaterialPipelineKey, NotShadowCaster},
    prelude::*,
    render::{
        mesh::{Indices, MeshTag, MeshVertexBufferLayoutRef},
        primitives::{Aabb, Frustum},
        render_resource::{AsBindGroup, Buffer, BufferDescriptor, BufferUsages, Extent3d, PrimitiveTopology, RenderPipelineDescriptor, ShaderRef, SpecializedMeshPipelineError, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension},
        renderer::{RenderDevice, RenderQueue},
        view::ViewVisibility,
    },
};

use atlas_world::{foliage::Records, lod::NodeKey};

use crate::{dev::config::config, render::MainCamera};

/// Records the buffer holds (8 bytes each: 96 MB).
const CAPACITY: u32 = 12 << 20;

/// Summed over builds, per level: nanoseconds, builds, records.
pub static BUILD_NS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
pub static BUILDS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
pub static RECORDS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
/// The same for today's grass: the tufts and their mesh.
pub static OLD_NS: AtomicU64 = AtomicU64::new(0);
pub static OLD_BUILDS: AtomicU64 = AtomicU64::new(0);

fn number(name: &str, default: f32) -> f32 {
    config().exp.iter().find_map(|f| f.strip_prefix(name)?.strip_prefix('=')?.parse().ok()).unwrap_or(default)
}

pub fn on() -> bool {
    crate::dev::exp("newgrass")
}

pub fn far() -> f32 {
    number("gfar", 200.0)
}

/// Tufts a square unit next to the camera.
pub fn full() -> f32 {
    3.0 * number("gden", 1.0)
}

/// Tufts wanted at distance `d`, over the full density (the shader's `wanted`).
fn wanted(d: f32) -> f32 {
    let smooth = |a: f32, b: f32, x: f32| {
        let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let mut k = 1.0;
    for (a, b, to) in [(30.0, 50.0, 0.4), (85.0, 120.0, 0.1), (190.0, 240.0, 0.02)] {
        k += (to - k) * smooth(a, b, d);
    }
    k * (1.0 - smooth(far() * 0.88, far(), d))
}

/// What node `key` holds a square unit, if it carries grass at all.
pub fn held(key: NodeKey) -> Option<f32> {
    // A level-L node is this far at the nearest: it would have split otherwise.
    let nearest = if key.level == 0 { 0.0 } else { (60 << key.level) as f32 };
    (key.level <= 2 && nearest < far()).then(|| full() * wanted(nearest * 0.8))
}

#[derive(Asset, TypePath, AsBindGroup, Clone)]
pub struct FarGrassMaterial {
    #[storage(0, read_only, buffer)]
    records: Buffer,
    #[texture(1, dimension = "2d_array")]
    #[sampler(2)]
    cards: Handle<Image>,
    #[uniform(3)]
    params: Vec4,
}

impl Material for FarGrassMaterial {
    fn vertex_shader() -> ShaderRef {
        "shaders/foliage/far_grass.wgsl".into()
    }
    fn fragment_shader() -> ShaderRef {
        "shaders/foliage/far_grass.wgsl".into()
    }
    fn prepass_vertex_shader() -> ShaderRef {
        "shaders/foliage/far_grass.wgsl".into()
    }
    fn prepass_fragment_shader() -> ShaderRef {
        "shaders/foliage/far_grass.wgsl".into()
    }
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Mask(0.5)
    }
    fn specialize(_: &MaterialPipeline<Self>, descriptor: &mut RenderPipelineDescriptor, layout: &MeshVertexBufferLayoutRef, _: MaterialPipelineKey<Self>) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.vertex.buffers = vec![layout.0.get_layout(&[Mesh::ATTRIBUTE_POSITION.at_shader_location(0)])?];
        descriptor.primitive.cull_mode = None;
        Ok(())
    }
}

/// A node's records waiting for their slot.
#[derive(Component)]
pub struct PendingGrass(pub Records, pub NodeKey, pub f32);

/// A node's grass in the buffer.
#[derive(Component)]
pub struct FarGrass {
    slot: u32,
    class: u32,
    /// The share of the full density held.
    share: f32,
    /// How many records have a priority below each 256th.
    below: Box<[u32; 257]>,
    records: Vec<[u32; 2]>,
    template: (u32, u32),
}

#[derive(Resource)]
struct FarGrassStore {
    buffer: Buffer,
    material: Handle<FarGrassMaterial>,
    free: HashMap<u32, Vec<u32>>,
    end: u32,
    templates: HashMap<(u32, u32), Handle<Mesh>>,
    uploaded: u64,
    full: bool,
}

/// `n` tufts of `quads` quads.
fn template(n: u32, quads: u32) -> Mesh {
    let mut positions = Vec::with_capacity((n * quads * 4) as usize);
    let mut indices = Vec::with_capacity((n * quads * 6) as usize);
    for i in 0..n {
        for q in 0..quads {
            let first = positions.len() as u32;
            for (u, v) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
                positions.push([u, v, (i * 2 + q) as f32]);
            }
            indices.extend([0, 1, 2, 0, 2, 3].map(|k| first + k));
        }
    }
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD).with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions).with_inserted_indices(Indices::U32(indices))
}

/// The next template size up: 64, 90, 128, 181, 256, ...
fn size_for(n: u32) -> u32 {
    let k = ((n.max(64) as f32 / 64.0).log2() * 2.0).ceil();
    (64.0 * (k / 2.0).exp2()).ceil() as u32
}

/// The two cards: grass, and grass with flower heads. Red is the blade's shade, green marks
/// a flower, alpha is 0 or 255.
fn cards(linear_mips: bool) -> Image {
    const S: usize = 32;
    let mut data = Vec::new();
    for layer in 0..2 {
        let mut top = vec![[0u8; 4]; S * S];
        let mut seed = 0x1234_5678u32 + layer;
        let mut rand = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed >> 8) as f32 / (1 << 24) as f32
        };
        for _ in 0..13 {
            let foot = 4.0 + rand() * 24.0;
            let tall = 14.0 + rand() * 17.0;
            let lean = (rand() - 0.5) * 14.0 + (foot - 16.0) * 0.35;
            let shade = 150.0 + rand() * 105.0;
            for row in 0..tall as usize {
                let t = row as f32 / tall;
                let x = foot + lean * t * t;
                let half = 1.5 * (1.0 - t) + 0.45;
                for px in 0..S {
                    if (px as f32 + 0.5 - x).abs() < half {
                        top[(S - 1 - row) * S + px] = [(shade * (0.7 + 0.3 * t)) as u8, 0, 0, 255];
                    }
                }
            }
        }
        if layer == 1 {
            for (x, y) in [(8, 6), (20, 3), (25, 11), (13, 13)] {
                for dy in 0..3 {
                    for dx in 0..3 {
                        if (dx, dy) != (0, 0) && (dx, dy) != (2, 2) {
                            top[(y + dy) * S + x + dx] = [255, 255, 0, 255];
                        }
                    }
                }
            }
        }
        // Mips that keep the share of pixels passing (Castaño): the alpha is the top texels'
        // share, cut at what leaves as many texels in as the top has.
        let coverage = top.iter().filter(|t| t[3] > 127).count() as f32 / (S * S) as f32;
        for mip in 0..6 {
            let size = S >> mip;
            let f = 1 << mip;
            let mut texels: Vec<([u32; 2], u32, f32)> = (0..size * size)
                .map(|j| {
                    let (mut sum, mut n) = ([0u32; 2], 0);
                    for dy in 0..f {
                        for dx in 0..f {
                            let t = top[((j / size) * f + dy) * S + (j % size) * f + dx];
                            if t[3] > 127 {
                                sum = [sum[0] + t[0] as u32, sum[1] + t[1] as u32];
                                n += 1;
                            }
                        }
                    }
                    (sum, n, n as f32 / (f * f) as f32)
                })
                .collect();
            let mut order: Vec<usize> = (0..texels.len()).collect();
            order.sort_by(|&a, &b| texels[b].2.total_cmp(&texels[a].2).then((a * 2654435761 % 1009).cmp(&(b * 2654435761 % 1009))));
            let pass = (coverage * texels.len() as f32).round() as usize;
            for (rank, &j) in order.iter().enumerate() {
                texels[j].2 = if rank < pass { 1.0 } else { 0.0 };
            }
            for (sum, n, a) in texels {
                let (r, g) = if n > 0 { (sum[0] / n, sum[1] / n) } else { (180, 0) };
                data.extend([r as u8, g as u8, 0, if a > 0.5 { 255 } else { 0 }]);
            }
        }
    }
    let mut image = Image::default();
    image.texture_descriptor.size = Extent3d { width: S as u32, height: S as u32, depth_or_array_layers: 2 };
    image.texture_descriptor.mip_level_count = 6;
    image.texture_descriptor.dimension = TextureDimension::D2;
    image.texture_descriptor.format = TextureFormat::Rgba8Unorm;
    image.asset_usage = RenderAssetUsages::RENDER_WORLD;
    image.data = Some(data);
    image.texture_view_descriptor = Some(TextureViewDescriptor { dimension: Some(TextureViewDimension::D2Array), ..default() });
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        mag_filter: ImageFilterMode::Nearest,
        min_filter: ImageFilterMode::Nearest,
        mipmap_filter: if linear_mips { ImageFilterMode::Linear } else { ImageFilterMode::Nearest },
        ..default()
    });
    image
}

fn setup(mut commands: Commands, device: Res<RenderDevice>, mut images: ResMut<Assets<Image>>, mut materials: ResMut<Assets<FarGrassMaterial>>) {
    let buffer = device.create_buffer(&BufferDescriptor { label: Some("far grass"), size: CAPACITY as u64 * 8, usage: BufferUsages::STORAGE | BufferUsages::COPY_DST, mapped_at_creation: false });
    let params = Vec4::new(full(), far(), crate::dev::exp("grings") as u32 as f32, 0.0);
    let material = materials.add(FarGrassMaterial { records: buffer.clone(), cards: images.add(cards(crate::dev::exp("gmip"))), params });
    commands.insert_resource(FarGrassStore { buffer, material, free: default(), end: 0, templates: default(), uploaded: 0, full: false });
}

/// Gives new records their slot and uploads them.
fn upload(mut commands: Commands, mut store: ResMut<FarGrassStore>, queue: Res<RenderQueue>, mut meshes: ResMut<Assets<Mesh>>, mut pending: Query<(Entity, &mut PendingGrass)>) {
    for (e, mut grass) in &mut pending {
        let (key, keep) = (grass.1, grass.2);
        let Records { records, min, max } = std::mem::replace(&mut grass.0, Records { records: Vec::new(), min: Vec3::ZERO, max: Vec3::ZERO });
        commands.entity(e).remove::<PendingGrass>();
        if records.is_empty() {
            continue;
        }
        let count = records.len() as u32;
        let class = (count + 1).next_power_of_two().max(64);
        let slot = match store.free.get_mut(&class).and_then(Vec::pop) {
            Some(slot) => slot,
            None if store.end + class <= CAPACITY => {
                store.end += class;
                store.end - class
            }
            None => {
                if !store.full {
                    warn!("far grass: the buffer is full");
                    store.full = true;
                }
                continue;
            }
        };
        let share = (keep / full()).min(1.0);
        let header = [count, (share * 65536.0).round() as u32];
        let mut bytes: Vec<u8> = Vec::with_capacity((count as usize + 1) * 8);
        for r in std::iter::once(&header).chain(&records) {
            bytes.extend(r[0].to_le_bytes());
            bytes.extend(r[1].to_le_bytes());
        }
        queue.write_buffer(&store.buffer, slot as u64 * 8, &bytes);
        store.uploaded += bytes.len() as u64;
        let mut below = Box::new([0u32; 257]);
        for r in &records {
            below[(r[1] >> 24) as usize + 1] += 1;
        }
        for i in 1..257 {
            below[i] += below[i - 1];
        }
        // Cards reach past their roots: 2 units to a side, 4 up.
        let step = key.step() as f32;
        let aabb = Aabb::from_min_max(min - Vec3::new(2.0, 0.1, 2.0) / step, max + Vec3::new(2.0, 4.0, 2.0) / step);
        let template_key = (size_for(1), 1);
        let mesh = store.templates.entry(template_key).or_insert_with(|| meshes.add(template(template_key.0, template_key.1))).clone();
        commands.entity(e).insert((
            Mesh3d(mesh),
            aabb,
            MeshMaterial3d(store.material.clone()),
            MeshTag(slot),
            NotShadowCaster,
            FarGrass { slot, class, share, below, records, template: template_key },
        ));
    }
}

/// Gives each node the smallest template that holds what its nearest point wants.
fn pick_templates(mut store: ResMut<FarGrassStore>, mut meshes: ResMut<Assets<Mesh>>, camera: Query<&GlobalTransform, MainCamera>, mut grass: Query<(&GlobalTransform, &Aabb, &mut Mesh3d, &mut FarGrass)>) {
    let Ok(camera) = camera.single() else { return };
    let eye = camera.translation();
    for (transform, aabb, mut mesh, mut g) in &mut grass {
        let a = transform.transform_point(Vec3::from(aabb.min()));
        let b = transform.transform_point(Vec3::from(aabb.max()));
        let d = eye.distance(eye.clamp(a.min(b), a.max(b)));
        let need = g.below[((wanted(d) / g.share * 256.0).ceil() as usize).min(256)];
        let key = (size_for(need), if d < 45.0 { 2 } else { 1 });
        if key != g.template {
            g.template = key;
            mesh.0 = store.templates.entry(key).or_insert_with(|| meshes.add(template(key.0, key.1))).clone();
        }
    }
}

fn release(trigger: Trigger<OnRemove, FarGrass>, grass: Query<&FarGrass>, store: Option<ResMut<FarGrassStore>>) {
    if let (Ok(g), Some(mut store)) = (grass.get(trigger.target()), store) {
        store.free.entry(g.class).or_default().push(g.slot);
    }
}

/// Once, two seconds before a screenshot: what is stored, what the camera draws.
fn report(
    mut done: Local<bool>,
    time: Res<Time>,
    ready: Option<Res<crate::loading::WorldReady>>,
    store: Option<Res<FarGrassStore>>,
    camera: Query<(&GlobalTransform, &Frustum), MainCamera>,
    grass: Query<(&GlobalTransform, &FarGrass, &ViewVisibility)>,
) {
    let Some(ready) = ready else { return };
    if *done || time.elapsed_secs() - ready.at < config().screenshot_secs - 1.5 {
        return;
    }
    *done = true;
    let old = OLD_BUILDS.load(Relaxed).max(1);
    info!("GRASS old builds {} mean {:.3} ms", OLD_BUILDS.load(Relaxed), OLD_NS.load(Relaxed) as f64 / old as f64 / 1e6);
    for l in 0..3 {
        let n = BUILDS[l].load(Relaxed);
        if n > 0 {
            info!("GRASS new L{l} builds {n} mean {:.3} ms, {} records a node", BUILD_NS[l].load(Relaxed) as f64 / n as f64 / 1e6, RECORDS[l].load(Relaxed) / n);
        }
    }
    let (Some(store), Ok((camera, frustum))) = (store, camera.single()) else { return };
    let eye = camera.translation();
    let (mut nodes, mut stored, mut seen, mut submitted, mut alive, mut alive_quads) = (0, 0u64, 0, 0u64, 0u64, 0u64);
    for (transform, g, visible) in &grass {
        nodes += 1;
        stored += g.records.len() as u64;
        if !visible.get() {
            continue;
        }
        seen += 1;
        submitted += (g.template.0 * g.template.1 * 2) as u64;
        let affine = transform.affine();
        for r in &g.records {
            let local = Vec3::new((r[0] & 4095) as f32 * 64.0 / 4095.0, (r[1] & 65535) as f32 * 64.0 / 65535.0, ((r[0] >> 12) & 4095) as f32 * 64.0 / 4095.0);
            let p = affine.transform_point3(local);
            let d = p.distance(eye);
            let u = ((r[1] >> 24) as f32 + 0.5) / 256.0 * g.share;
            if u < wanted(d) && frustum.half_spaces.iter().take(5).all(|h| h.normal().dot(p) + h.d() > -1.0) {
                alive += 1;
                alive_quads += if d < 40.0 { 2 } else { 1 };
            }
        }
    }
    info!(
        "GRASS nodes {nodes} ({seen} drawn), stored {} k records {:.2} MB, slots {:.2} MB, uploaded {:.2} MB, submitted {} k triangles, alive in view {} k tufts {} k triangles",
        stored / 1000,
        stored as f64 * 8.0 / 1e6,
        store.end as f64 * 8.0 / 1e6,
        store.uploaded as f64 / 1e6,
        submitted / 1000,
        alive / 1000,
        alive_quads * 2 / 1000
    );
}

pub struct FarGrassPlugin;

impl Plugin for FarGrassPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, report);
        if on() {
            app.add_plugins(MaterialPlugin::<FarGrassMaterial>::default())
                .add_systems(Startup, setup)
                .add_systems(PostUpdate, (upload, pick_templates).chain().before(bevy::transform::TransformSystem::TransformPropagate))
                .add_observer(release);
        }
    }
}
