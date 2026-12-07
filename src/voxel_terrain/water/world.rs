//! Water in the game (branch `water-in-world`, to judge its looks): F pours
//! a source where the cursor points, G takes the nearest source away. The
//! sim runs on the window's samples at `Config::water_hz`, spreading
//! `Config::water_spread` cells; the whole window's water is one mesh,
//! rebuilt when the water changes. Sources are kept in world cells, so a
//! window move re-places them and settles again. Not saved yet.

use bevy::{
    pbr::{DistanceFog, NotShadowCaster},
    platform::collections::HashSet,
    prelude::*,
};

use super::{
    film::mesh as water_mesh,
    render::{water_bevy_mesh, water_material, WaterMaterial},
    sim::{Ground, Water, WaterSim},
};
use crate::voxel_terrain::{config::Config, demo::cursor_ray, render::MainCamera, stream::replace_mesh, world::terrain::Terrain};

/// Samples (world) whose ground changed: the water there recomputes.
#[derive(Event, Clone, Copy, Debug)]
pub struct GroundEdited {
    pub min: IVec3,
    pub max: IVec3,
}

#[derive(Resource)]
pub struct WorldWater {
    sim: WaterSim,
    /// The window origin the sim is laid on (world samples).
    origin: IVec3,
    /// Every source, in world cells.
    sources: HashSet<IVec3>,
    clock: f32,
    dirty: bool,
    entity: Option<Entity>,
    material: Handle<WaterMaterial>,
}

impl WorldWater {
    pub fn wet_cells(&self) -> usize {
        self.sim.wet().count()
    }
}

pub struct WorldWaterPlugin;

impl Plugin for WorldWaterPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(MaterialPlugin::<WaterMaterial>::default()).add_event::<GroundEdited>().add_systems(Startup, setup_water);
    }
}

fn setup_water(mut commands: Commands, mut materials: ResMut<Assets<WaterMaterial>>) {
    // Screenshot runs hold the ripples still, so runs compare.
    let material = materials.add(water_material(std::env::var_os("BEVY_VERSE_SCREENSHOT").is_some()));
    commands.insert_resource(WorldWater {
        sim: WaterSim::new(UVec3::splat(2), 7),
        origin: IVec3::MAX,
        sources: HashSet::default(),
        clock: 0.0,
        dirty: false,
        entity: None,
        material,
    });
}

/// F: a source in the open cell where the cursor meets the ground; G: the
/// source nearest there (within 3 cells) goes.
pub fn pour_water(
    keys: Res<ButtonInput<KeyCode>>,
    windows: Query<&Window>,
    cameras: Query<(&Camera, &GlobalTransform), MainCamera>,
    terrain: Res<Terrain>,
    mut water: ResMut<WorldWater>,
) {
    let (pour, take) = (keys.just_pressed(KeyCode::KeyF), keys.just_pressed(KeyCode::KeyG));
    if !pour && !take || water.origin != terrain.origin() {
        return;
    }
    let Some((origin, dir)) = cursor_ray(&windows, &cameras) else { return };
    let o = terrain.origin();
    let Some(hit) = terrain.raycast(origin - o.as_vec3(), dir, 400.0) else {
        info!("water: the cursor doesn't meet the window's ground");
        return;
    };
    // Water lives at empty samples (integer points): the open sample nearest
    // a point just in front of the hit, among the 3³ round it.
    let near = hit - dir.normalize() * 0.5;
    let cell = near.round().as_ivec3();
    if pour {
        let water = &mut *water;
        let mut candidates: Vec<IVec3> = (0..27)
            .map(|i| cell + IVec3::new(i % 3 - 1, i / 3 % 3 - 1, i / 9 - 1))
            .collect();
        candidates.sort_by(|a, b| {
            a.as_vec3().distance_squared(near).total_cmp(&b.as_vec3().distance_squared(near))
        });
        for c in candidates {
            if water.sim.add_source(&*terrain, c) {
                water.sources.insert(c + o);
                info!("water: a source at {}", c + o);
                return;
            }
        }
        info!("water: no open cell at {}", cell + o);
    } else {
        let near = water.sources.iter().copied().filter(|s| (*s - o - cell).abs().max_element() <= 3).min_by_key(|s| (*s - o - cell).length_squared());
        if let Some(s) = near {
            water.sources.remove(&s);
            water.sim.remove_source(s - o);
        }
    }
}

/// Lays the sim on the window (again when it moved), follows ground edits,
/// ticks at `water_hz`, scrolls the texture and remeshes what changed.
pub fn run_water(
    mut commands: Commands,
    time: Res<Time>,
    config: Res<Config>,
    terrain: Res<Terrain>,
    mut edited: EventReader<GroundEdited>,
    mut water: ResMut<WorldWater>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<WaterMaterial>>,
    fog: Query<&DistanceFog, MainCamera>,
) {
    let water = &mut *water;
    let o = terrain.origin();
    if water.origin != o {
        let t = std::time::Instant::now();
        water.sim = WaterSim::new(terrain.extent(), config.water_spread);
        water.origin = o;
        for &s in &water.sources {
            water.sim.add_source(&*terrain, s - o);
        }
        let ticks = water.sim.settle(&*terrain, 2000);
        water.dirty = true;
        if !water.sources.is_empty() {
            info!("water: laid on the window at {o}, settled in {ticks} ticks ({:?})", t.elapsed());
        }
    }
    let mut changed = false;
    for e in edited.read() {
        water.sim.ground_changed(&*terrain, e.min - o, e.max - o);
        changed = true;
    }
    if changed {
        // Sources in cells the ground filled are gone.
        let sim = &water.sim;
        let inside = |c: IVec3| c.cmpge(IVec3::ZERO).all() && c.cmplt(sim.cells().as_ivec3()).all();
        water.sources.retain(|&s| !inside(s - o) || sim.get(s - o) == Water::Source);
    }
    water.clock += time.delta_secs();
    let step = 1.0 / config.water_hz;
    let mut ticks = 0;
    while water.clock >= step && ticks < 4 {
        water.clock -= step;
        ticks += 1;
        if water.sim.active_count() > 0 && !water.sim.tick(&*terrain).is_empty() {
            water.dirty = true;
        }
    }
    water.clock = water.clock.min(step);
    // The sky it reflects: the fog's colour (day, dusk, night, caves).
    if let Ok(fog) = fog.single() {
        let c = fog.color.to_linear();
        let sky = Vec3::new(c.red, c.green, c.blue);
        if materials.get(&water.material).is_some_and(|m| m.extension.sky.truncate().distance(sky) > 0.004) {
            if let Some(m) = materials.get_mut(&water.material) {
                m.extension.sky = sky.extend(m.extension.sky.w);
            }
        }
    }
    if !water.dirty {
        return;
    }
    water.dirty = false;
    let m = water_mesh(&water.sim, &*terrain, IVec3::ZERO, water.sim.cells().as_ivec3());
    if m.indices.is_empty() {
        if let Some(e) = water.entity.take() {
            commands.entity(e).despawn();
        }
        return;
    }
    let mesh = water_bevy_mesh(&m, o.as_vec3());
    // The entity stays and takes the new mesh: a new entity is drawn only
    // from the next frame, so respawning it made the water blink.
    match water.entity {
        Some(e) => replace_mesh(&mut commands, &mut meshes, e, mesh),
        None => {
            water.entity = Some(commands.spawn((Mesh3d(meshes.add(mesh)), MeshMaterial3d(water.material.clone()), NotShadowCaster, Transform::default(), Name::new("water"))).id());
        }
    }
}
