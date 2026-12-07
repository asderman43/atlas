//! Water in the game (`docs/volume-water.md`). While F is held, 8 levels
//! of still water (a full sample) are poured each tick where the cursor
//! points; while G is held, the water round it is taken away.
//!
//! Still water is kept in world samples and simulated inside the window.
//! Rivers run from its springs on the window's samples, and are laid again
//! when the window moves. The water is drawn per window chunk by marching
//! cubes (`volume.rs`); a chunk is remeshed only when its water changed.
//! Not saved yet.

use bevy::{
    pbr::{DistanceFog, NotShadowCaster},
    platform::collections::HashMap,
    prelude::*,
};

use super::{
    render::{water_material, WaterMaterial},
    rivers::{step, Rivers},
    still::{Changes, Land, StillWater, FULL},
    volume::{drawn, WaterGrid},
};
use crate::voxel_terrain::{
    config::Config,
    demo::cursor_ray,
    render::MainCamera,
    stream::replace_mesh,
    world::terrain::Terrain,
};

/// Samples (world) whose ground changed: the water there recomputes.
#[derive(Event, Clone, Copy, Debug)]
pub struct GroundEdited {
    pub min: IVec3,
    pub max: IVec3,
}

/// The window's samples, in world coordinates.
pub struct WindowLand<'a>(pub &'a Terrain);

impl Land for WindowLand<'_> {
    fn inside(&self, c: IVec3) -> bool {
        let l = c - self.0.origin();
        let d = self.0.dims();
        l.cmpge(IVec3::ZERO).all() && (l.x as usize) < d[0] && (l.y as usize) < d[1] && (l.z as usize) < d[2]
    }
    fn solid(&self, c: IVec3) -> bool {
        self.0.get_i(c - self.0.origin()).is_none_or(|s| s.is_solid())
    }
}

/// Remeshed chunks per frame, at most (the rest wait a frame).
const MESHES_PER_FRAME: usize = 6;

/// Ticks per frame, at most (a slow frame doesn't pile them up).
const TICKS_PER_FRAME: u32 = 4;

/// Samples round the cursor G takes water from.
const DRAIN_RADIUS: i32 = 2;

#[derive(Resource)]
pub struct WorldWater {
    still: StillWater,
    rivers: Rivers,
    grid: Option<WaterGrid>,
    /// The window origin the rivers and grid are laid on (world samples).
    origin: IVec3,
    clock: f32,
    /// Where F pours this frame: open samples nearest the cursor, nearest
    /// first (world).
    pour_at: Vec<IVec3>,
    /// Where G drains this frame (world).
    drain_at: Option<IVec3>,
    /// Rivers changed since their trees were grown.
    trees_stale: bool,
    entities: HashMap<UVec3, Entity>,
    material: Handle<WaterMaterial>,
}

impl WorldWater {
    pub fn wet_cells(&self) -> usize {
        self.still.wet().count() + self.rivers.wet().count()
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
        still: StillWater::new(),
        rivers: Rivers::new(UVec3::splat(2), IVec3::MAX, 7),
        grid: None,
        origin: IVec3::MAX,
        clock: 0.0,
        pour_at: Vec::new(),
        drain_at: None,
        trees_stale: false,
        entities: HashMap::default(),
        material,
    });
}

/// F (held): where the water goes, the open samples by the cursor's hit;
/// G (held): where it is taken from.
pub fn pour_water(
    keys: Res<ButtonInput<KeyCode>>,
    windows: Query<&Window>,
    cameras: Query<(&Camera, &GlobalTransform), MainCamera>,
    terrain: Res<Terrain>,
    mut water: ResMut<WorldWater>,
) {
    let (pour, take) = (keys.pressed(KeyCode::KeyF), keys.pressed(KeyCode::KeyG));
    water.pour_at.clear();
    water.drain_at = None;
    if !pour && !take || water.origin != terrain.origin() {
        return;
    }
    let Some((origin, dir)) = cursor_ray(&windows, &cameras) else { return };
    let o = terrain.origin();
    let Some(hit) = terrain.raycast(origin - o.as_vec3(), dir, 400.0) else {
        if keys.just_pressed(KeyCode::KeyF) || keys.just_pressed(KeyCode::KeyG) {
            info!("water: the cursor doesn't meet the window's ground");
        }
        return;
    };
    // Water lives at empty samples (integer points): the open samples
    // round a point just in front of the hit, nearest first.
    let near = hit - dir.normalize() * 0.5 + o.as_vec3();
    let cell = near.round().as_ivec3();
    if pour {
        let land = WindowLand(&terrain);
        let mut candidates: Vec<IVec3> = (0..27).map(|i| cell + IVec3::new(i % 3 - 1, i / 3 % 3 - 1, i / 9 - 1)).filter(|&c| land.open(c)).collect();
        candidates.sort_by(|a, b| a.as_vec3().distance_squared(near).total_cmp(&b.as_vec3().distance_squared(near)));
        water.pour_at = candidates;
    } else {
        water.drain_at = Some(cell);
    }
}

/// Lays the rivers and the grid on the window (again when it moved),
/// follows ground edits, pours and drains, ticks at `water_hz` and
/// remeshes the chunks whose water changed.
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
    let land = WindowLand(&terrain);
    let o = terrain.origin();
    if water.origin != o || water.grid.is_none() {
        let t = std::time::Instant::now();
        let d = terrain.dims();
        water.rivers = Rivers::new(UVec3::new(d[0] as u32, d[1] as u32, d[2] as u32), o, config.water_spread);
        water.origin = o;
        // Water the window's old edge held in comes free.
        water.still.wake_all();
        water.rivers.set_springs(&land, &water.still, water.still.springs());
        water.grid = Some(WaterGrid::new(&*terrain));
        let wet: Vec<IVec3> = water.still.wet().map(|(c, _)| c).filter(|&c| land.inside(c)).collect();
        for c in wet {
            set_cell(water, c);
        }
        if let Some(grid) = &mut water.grid {
            grid.touch_all();
        }
        water.trees_stale = true;
        if water.still.total() > 0 {
            info!("water: laid on the window at {o} ({:?})", t.elapsed());
        }
    }
    let mut changes = Changes::default();
    for e in edited.read() {
        water.still.ground_changed(&land, e.min, e.max, &mut changes);
        water.rivers.ground_changed(&land, &water.still, e.min - 1, e.max + 1);
        if let Some(grid) = &mut water.grid {
            grid.touch(e.min - o, e.max - o);
        }
    }
    water.clock += time.delta_secs();
    let period = 1.0 / config.water_hz;
    let mut ticks = 0;
    while water.clock >= period && ticks < TICKS_PER_FRAME {
        water.clock -= period;
        ticks += 1;
        // F pours a full sample a tick, as much as fits nearest the cursor.
        let mut left = FULL;
        for &c in &water.pour_at {
            left -= water.still.pour(&land, c, left, &mut changes);
            if left == 0 {
                break;
            }
        }
        if let Some(c) = water.drain_at {
            water.still.drain(c, DRAIN_RADIUS, &mut changes);
        }
        let (redraw, rivers_changed) = step(&mut water.still, &mut water.rivers, &land, &[], std::mem::take(&mut changes));
        water.trees_stale |= rivers_changed;
        for c in redraw {
            set_cell(water, c);
        }
    }
    water.clock = water.clock.min(period);
    if !changes.cells.is_empty() {
        // Edits between ticks.
        water.rivers.still_changed(&changes.wetness);
        for c in changes.cells {
            set_cell(water, c);
        }
    }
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
    let Some(grid) = &mut water.grid else { return };
    grid.animate(time.delta_secs());
    let mut dirty = grid.take_dirty();
    if dirty.is_empty() {
        return;
    }
    if water.trees_stale {
        water.rivers.grow_trees(&land, &water.still);
        water.trees_stale = false;
    }
    if dirty.len() > MESHES_PER_FRAME {
        for &k in &dirty[MESHES_PER_FRAME..] {
            grid.mark(k);
        }
        dirty.truncate(MESHES_PER_FRAME);
    }
    let (rivers, still) = (&water.rivers, &water.still);
    for k in dirty {
        let mesh = grid.mesh(&*terrain, k, |c| rivers.flow(&land, still, c + o));
        // An entity stays and takes the new mesh: a new entity is drawn only
        // from the next frame, so respawning it made the water blink.
        match (mesh, water.entities.get(&k)) {
            (Some(mesh), Some(&e)) => replace_mesh(&mut commands, &mut meshes, e, mesh),
            (Some(mesh), None) => {
                let e = commands.spawn((Mesh3d(meshes.add(mesh)), MeshMaterial3d(water.material.clone()), NotShadowCaster, Transform::default(), Name::new("water"))).id();
                water.entities.insert(k, e);
            }
            (None, Some(_)) => {
                if let Some(e) = water.entities.remove(&k) {
                    commands.entity(e).despawn();
                }
            }
            (None, None) => {}
        }
    }
}

/// The grid's value at world sample `c`, from the still water and rivers.
fn set_cell(water: &mut WorldWater, c: IVec3) {
    let Some(grid) = &mut water.grid else { return };
    let (value, flags) = drawn(&water.still, &water.rivers, c);
    grid.set(c - water.origin, value, flags);
}
