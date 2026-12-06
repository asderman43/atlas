//! Animals (`docs/animals.md`): sheep, cows and pigs wander the grassland
//! round the camera's focus, Minecraft's passive mobs. They spawn on grass
//! in the window, walk and graze, turn back at cliffs and water, shy away
//! from the character, and go when left far behind. Ground and water come
//! from the window's samples ([`Terrain::raycast`], [`WaterField`]), so
//! edits count at once. Off in screenshot runs (they would differ run to
//! run) unless `BEVY_VERSE_ANIMALS=1`.

use crate::voxel_terrain::{
    isosurface::Material,
    player::{PlayMode, Player},
    stream::TerrainLod,
    water::render::WaterField,
    world::terrain::Terrain,
};
use bevy::{
    prelude::*,
    render::{mesh::Indices, render_asset::RenderAssetUsages, render_resource::PrimitiveTopology},
};
use bevy_panorbit_camera::PanOrbitCamera;
use std::f32::consts::{PI, TAU};

/// How many are about at once.
const HERD: usize = 18;
/// Spawned this far from the focus...
const SPAWN: (f32, f32) = (24.0, 75.0);
/// ...and gone past this.
const GONE: f32 = 115.0;
/// The character this near: they shy away.
const SHY: f32 = 3.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Sheep,
    Cow,
    Pig,
    Chicken,
}

impl Kind {
    const ALL: [Kind; 4] = [Kind::Sheep, Kind::Cow, Kind::Pig, Kind::Chicken];

    /// Body length, width, height; leg length; head size.
    fn size(self) -> (Vec3, f32, f32) {
        match self {
            Kind::Sheep => (Vec3::new(1.0, 0.62, 0.62), 0.45, 0.42),
            Kind::Cow => (Vec3::new(1.35, 0.7, 0.72), 0.62, 0.48),
            Kind::Pig => (Vec3::new(0.9, 0.56, 0.5), 0.3, 0.44),
            Kind::Chicken => (Vec3::new(0.42, 0.3, 0.3), 0.2, 0.2),
        }
    }

    /// Body, head and leg colours (linear).
    fn colours(self) -> [Vec3; 3] {
        match self {
            Kind::Sheep => [Vec3::new(0.85, 0.84, 0.8), Vec3::new(0.18, 0.15, 0.13), Vec3::new(0.2, 0.17, 0.15)],
            Kind::Cow => [Vec3::new(0.25, 0.14, 0.08), Vec3::new(0.82, 0.8, 0.76), Vec3::new(0.2, 0.12, 0.07)],
            Kind::Pig => [Vec3::new(0.86, 0.5, 0.5), Vec3::new(0.9, 0.55, 0.55), Vec3::new(0.78, 0.44, 0.44)],
            Kind::Chicken => [Vec3::new(0.9, 0.88, 0.84), Vec3::new(0.92, 0.9, 0.86), Vec3::new(0.85, 0.5, 0.1)],
        }
    }

    fn speed(self) -> f32 {
        match self {
            Kind::Sheep => 1.1,
            Kind::Cow => 0.9,
            Kind::Pig => 1.2,
            Kind::Chicken => 1.4,
        }
    }

    /// Where its legs hang from (x forward, z left), relative to the
    /// body's middle: four, or a chicken's two.
    fn hips(self) -> Vec<(bool, bool, Vec2)> {
        let half = self.size().0 * 0.5;
        if self == Kind::Chicken {
            return vec![(true, true, Vec2::new(0.0, -0.08)), (false, false, Vec2::new(0.0, 0.08))];
        }
        [(true, true), (true, false), (false, true), (false, false)]
            .into_iter()
            .map(|(front, left)| (front, left, Vec2::new(if front { half.x - 0.15 } else { -half.x + 0.15 }, if left { -half.y + 0.12 } else { half.y - 0.12 })))
            .collect()
    }
}

/// One animal: its feet in the world, heading (radians about +y, 0 facing
/// +x), and what it is doing.
#[derive(Component)]
pub struct Animal {
    pub kind: Kind,
    pub feet: Vec3,
    heading: f32,
    turn_to: f32,
    walking: bool,
    /// Seconds left of this walk or rest.
    timer: f32,
    /// Leg swing phase.
    phase: f32,
    /// Falling speed (dug out from under it).
    fall: f32,
}

#[derive(Component)]
pub struct Leg {
    front: bool,
    left: bool,
}

/// The meshes and material, and the spawner's state.
#[derive(Resource)]
pub struct Herd {
    pub on: bool,
    bodies: Vec<Handle<Mesh>>,
    legs: Vec<Handle<Mesh>>,
    material: Handle<StandardMaterial>,
    rng: u32,
    next_try: f32,
}

impl Herd {
    fn random(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        (self.rng >> 8) as f32 / (1 << 24) as f32
    }
}

/// Cuboids into one mesh, with a colour each: `(min, max, colour)`.
fn boxes(parts: &[(Vec3, Vec3, Vec3)]) -> Mesh {
    let (mut pos, mut nor, mut col, mut idx) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for &(a, b, c) in parts {
        // Faces: normal, then four corners counter-clockwise from outside.
        let faces: [(Vec3, [Vec3; 4]); 6] = [
            (Vec3::X, [Vec3::new(b.x, a.y, a.z), Vec3::new(b.x, b.y, a.z), Vec3::new(b.x, b.y, b.z), Vec3::new(b.x, a.y, b.z)]),
            (Vec3::NEG_X, [Vec3::new(a.x, a.y, b.z), Vec3::new(a.x, b.y, b.z), Vec3::new(a.x, b.y, a.z), Vec3::new(a.x, a.y, a.z)]),
            (Vec3::Y, [Vec3::new(a.x, b.y, a.z), Vec3::new(a.x, b.y, b.z), Vec3::new(b.x, b.y, b.z), Vec3::new(b.x, b.y, a.z)]),
            (Vec3::NEG_Y, [Vec3::new(a.x, a.y, b.z), Vec3::new(a.x, a.y, a.z), Vec3::new(b.x, a.y, a.z), Vec3::new(b.x, a.y, b.z)]),
            (Vec3::Z, [Vec3::new(b.x, a.y, b.z), Vec3::new(b.x, b.y, b.z), Vec3::new(a.x, b.y, b.z), Vec3::new(a.x, a.y, b.z)]),
            (Vec3::NEG_Z, [Vec3::new(a.x, a.y, a.z), Vec3::new(a.x, b.y, a.z), Vec3::new(b.x, b.y, a.z), Vec3::new(b.x, a.y, a.z)]),
        ];
        for (n, corners) in faces {
            let base = pos.len() as u32;
            for p in corners {
                pos.push(p.to_array());
                nor.push(n.to_array());
                col.push([c.x, c.y, c.z, 1.0]);
            }
            idx.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }
    }
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, nor)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, col)
        .with_inserted_indices(Indices::U32(idx))
}

/// Body and head, facing +x, feet at y 0.
fn body_mesh(kind: Kind) -> Mesh {
    let (body, leg, head) = kind.size();
    let [cb, ch, _] = kind.colours();
    let half = body * 0.5;
    let mut parts = vec![(Vec3::new(-half.x, leg, -half.y), Vec3::new(half.x, leg + body.z, half.y), cb)];
    // The head, forward and a little up; a snout for the pig, a face for
    // the sheep.
    let hx = half.x - 0.05;
    // A chicken's head sits up on its neck, over the front of the body.
    let (hx, hy) = if kind == Kind::Chicken { (half.x - 0.14, leg + body.z * 0.8) } else { (hx, leg + body.z * 0.55) };
    parts.push((Vec3::new(hx, hy, -head * 0.5), Vec3::new(hx + head, hy + head, head * 0.5), ch));
    match kind {
        Kind::Chicken => {
            // Beak, comb, wattle; a tail up at the back.
            parts.push((Vec3::new(hx + head, hy + 0.07, -0.035), Vec3::new(hx + head + 0.07, hy + 0.12, 0.035), Vec3::new(0.9, 0.55, 0.1)));
            parts.push((Vec3::new(hx + 0.04, hy + head, -0.02), Vec3::new(hx + head - 0.02, hy + head + 0.06, 0.02), Vec3::new(0.8, 0.08, 0.06)));
            parts.push((Vec3::new(hx + head - 0.02, hy + 0.0, -0.02), Vec3::new(hx + head + 0.02, hy + 0.07, 0.02), Vec3::new(0.8, 0.08, 0.06)));
            parts.push((Vec3::new(-half.x - 0.06, leg + body.z * 0.5, -0.1), Vec3::new(-half.x + 0.08, leg + body.z + 0.12, 0.1), cb));
        }
        Kind::Pig => parts.push((Vec3::new(hx + head, hy + 0.08, -0.12), Vec3::new(hx + head + 0.08, hy + 0.24, 0.12), Vec3::new(0.95, 0.62, 0.62))),
        Kind::Cow => {
            // Horns, and white patches on the flanks.
            for z in [-1.0, 1.0] {
                parts.push((Vec3::new(hx + 0.12, hy + head, z * head * 0.5 - 0.04), Vec3::new(hx + 0.2, hy + head + 0.12, z * head * 0.5 + 0.04), Vec3::new(0.85, 0.82, 0.7)));
            }
            parts.push((Vec3::new(-0.3, leg + 0.15, -half.y - 0.01), Vec3::new(0.15, leg + body.z - 0.1, half.y + 0.01), Vec3::new(0.82, 0.8, 0.76)));
        }
        Kind::Sheep => parts.push((Vec3::new(hx - 0.06, hy + 0.06, -head * 0.55), Vec3::new(hx + 0.1, hy + head + 0.06, head * 0.55), cb)),
    }
    boxes(&parts)
}

/// A leg hanging from its hip at y 0.
fn leg_mesh(kind: Kind) -> Mesh {
    let (_, leg, _) = kind.size();
    let [_, _, cl] = kind.colours();
    let w = if kind == Kind::Chicken { 0.025 } else { 0.09 };
    boxes(&[(Vec3::new(-w, -leg, -w), Vec3::new(w, 0.0, w), cl)])
}

pub fn setup_herd(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let screenshot = std::env::var("BEVY_VERSE_SCREENSHOT").is_ok();
    let on = match std::env::var("BEVY_VERSE_ANIMALS").ok().as_deref() {
        Some("0") => false,
        Some(_) => true,
        None => !screenshot,
    };
    commands.insert_resource(Herd {
        on,
        bodies: Kind::ALL.iter().map(|&k| meshes.add(body_mesh(k))).collect(),
        legs: Kind::ALL.iter().map(|&k| meshes.add(leg_mesh(k))).collect(),
        material: materials.add(StandardMaterial { base_color: Color::WHITE, perceptual_roughness: 0.9, ..default() }),
        rng: 0x2545_f491,
        next_try: 0.0,
    });
}

/// The ground under window-local `p`: the first surface within `depth`
/// below it, in world units, with its material; `None` outside the window.
fn ground(terrain: &Terrain, p: Vec3, depth: f32) -> Option<(f32, Material)> {
    let o = terrain.origin().as_vec3();
    let local = p - o;
    let dims = Vec3::from_array(terrain.dims().map(|d| d as f32));
    if local.cmplt(Vec3::splat(1.0)).any() || local.cmpge(dims - 2.0).any() {
        return None;
    }
    let hit = terrain.raycast(local, Vec3::NEG_Y, depth)?;
    let s = (hit - Vec3::Y * 0.5).round().as_uvec3().min(UVec3::from_array(terrain.dims().map(|d| d as u32 - 1)));
    Some((hit.y + o.y, terrain.get(s.x as usize, s.y as usize, s.z as usize).material()))
}

fn wet(field: &WaterField, terrain: &Terrain, p: Vec3) -> bool {
    field.value_at(p - terrain.origin().as_vec3()) > 0.0
}

/// Spawns animals on grass round the focus while the herd is short.
#[allow(clippy::too_many_arguments)]
pub fn spawn_animals(
    mut commands: Commands,
    time: Res<Time>,
    mut herd: ResMut<Herd>,
    terrain: Res<Terrain>,
    field: Res<WaterField>,
    lod: Res<TerrainLod>,
    animals: Query<(Entity, &Animal)>,
    focus: Query<&PanOrbitCamera>,
) {
    let Ok(focus) = focus.single().map(|o| o.focus) else { return };
    // Left far behind (or out of the window): gone.
    let mut count = 0;
    for (e, a) in &animals {
        if a.feet.xz().distance(focus.xz()) > GONE || ground(&terrain, a.feet + Vec3::Y * 2.0, 40.0).is_none() {
            commands.entity(e).despawn();
        } else {
            count += 1;
        }
    }
    if !herd.on || count >= HERD || time.elapsed_secs() < herd.next_try {
        return;
    }
    herd.next_try = time.elapsed_secs() + 0.4;
    let (a, r) = (herd.random() * TAU, SPAWN.0 + (SPAWN.1 - SPAWN.0) * herd.random());
    let at = focus.xz() + Vec2::from_angle(a) * r;
    let biome = lod.gen.climate(at).biome();
    if biome.desert > 0.3 || biome.tundra > 0.6 {
        return;
    }
    // Grass in the open, out of the water, from above the generated
    // surface (caves under it don't count).
    let top = lod.gen.shape(at.x, at.y).height + 12.0;
    let Some((y, material)) = ground(&terrain, Vec3::new(at.x, top, at.y), 40.0) else { return };
    let feet = Vec3::new(at.x, y, at.y);
    if material != Material::Grass || wet(&field, &terrain, feet + Vec3::Y * 0.3) {
        return;
    }
    // Plains and savanna favour cattle and sheep; woods, pigs.
    let k = herd.random();
    let kind = if k < 0.12 + 0.08 * biome.plains {
        Kind::Chicken
    } else if k < 0.45 + 0.2 * biome.plains {
        Kind::Sheep
    } else if k < 0.74 + 0.2 * biome.savanna {
        Kind::Cow
    } else {
        Kind::Pig
    };
    let i = Kind::ALL.iter().position(|&x| x == kind).unwrap();
    let heading = herd.random() * TAU;
    let (_, leg, _) = kind.size();
    let (body, legs, material) = (herd.bodies[i].clone(), herd.legs[i].clone(), herd.material.clone());
    commands
        .spawn((
            Animal { kind, feet, heading, turn_to: heading, walking: false, timer: 1.0 + 3.0 * herd.random(), phase: 0.0, fall: 0.0 },
            Mesh3d(body),
            MeshMaterial3d(material.clone()),
            Transform::from_translation(feet).with_rotation(Quat::from_rotation_y(heading)),
        ))
        .with_children(|c| {
            for (front, left, hip) in kind.hips() {
                let at = Vec3::new(hip.x, leg, hip.y);
                c.spawn((Leg { front, left }, Mesh3d(legs.clone()), MeshMaterial3d(material.clone()), Transform::from_translation(at)));
            }
        });
}

/// Walks, rests and turns each animal; keeps it on the ground.
#[allow(clippy::too_many_arguments)]
pub fn move_animals(
    time: Res<Time>,
    mut herd: ResMut<Herd>,
    terrain: Res<Terrain>,
    field: Res<WaterField>,
    mode: Res<PlayMode>,
    players: Query<&Player>,
    mut animals: Query<(&mut Animal, &mut Transform, &Children)>,
    mut legs: Query<(&Leg, &mut Transform), Without<Animal>>,
) {
    let dt = time.delta_secs().min(0.05);
    let player = players.single().ok().filter(|_| mode.on).map(|p| p.feet);
    for (mut a, mut t, children) in &mut animals {
        a.timer -= dt;
        // Shy of the character: turn away and hurry.
        let mut hurry = 1.0;
        if let Some(p) = player {
            let away = a.feet.xz() - p.xz();
            if away.length() < SHY {
                a.turn_to = heading_of(away);
                a.walking = true;
                a.timer = a.timer.max(1.5);
                hurry = 2.2;
            }
        }
        if a.timer <= 0.0 {
            a.walking = !a.walking && herd.random() < 0.7;
            a.timer = if a.walking { 2.0 + 4.0 * herd.random() } else { 1.5 + 5.0 * herd.random() };
            if a.walking {
                a.turn_to = a.heading + (herd.random() - 0.5) * PI;
            }
        }
        // Turn toward where it means to go, the short way round.
        let diff = (a.turn_to - a.heading + PI).rem_euclid(TAU) - PI;
        a.heading += diff.clamp(-2.5 * dt, 2.5 * dt);

        if a.walking {
            let dir = Vec3::new(a.heading.cos(), 0.0, -a.heading.sin());
            let next = a.feet + dir * a.kind.speed() * hurry * dt;
            // A step it can take: no steeper than 40° up (a frame's step is
            // tiny, so a height limit alone let them climb cliffs), at
            // most three down, not into water.
            let run = (next - a.feet).length();
            let ok = ground(&terrain, next + Vec3::Y * 1.2, 4.5)
                .filter(|&(y, _)| y - a.feet.y < run * 0.84 + 0.02 && !wet(&field, &terrain, Vec3::new(next.x, y + 0.3, next.z)));
            match ok {
                Some((y, _)) => {
                    a.feet = Vec3::new(next.x, y, next.z);
                    a.phase += dt * a.kind.speed() * hurry * 7.0;
                }
                None => {
                    // Turn back and rest a moment.
                    a.turn_to = a.heading + PI * (0.75 + 0.5 * herd.random());
                    a.walking = false;
                    a.timer = 0.6;
                }
            }
        }
        // Ground taken away from under it: it falls.
        match ground(&terrain, a.feet + Vec3::Y * 0.3, 0.6) {
            Some((y, _)) if a.fall >= 0.0 => {
                a.feet.y = y;
                a.fall = 0.0;
            }
            _ => {
                a.fall += 18.0 * dt;
                let drop = a.fall * dt;
                match ground(&terrain, a.feet + Vec3::Y * 0.3, drop + 0.3) {
                    Some((y, _)) => {
                        a.feet.y = y;
                        a.fall = 0.0;
                    }
                    None => a.feet.y -= drop,
                }
            }
        }
        if !a.walking {
            a.phase *= 1.0 - (6.0 * dt).min(1.0);
        }
        t.translation = a.feet;
        t.rotation = Quat::from_rotation_y(a.heading);
        let swing = a.phase.sin() * 0.5 * if a.walking { 1.0 } else { a.phase.abs().min(1.0) };
        for &c in children {
            if let Ok((leg, mut lt)) = legs.get_mut(c) {
                let s = if leg.front == leg.left { swing } else { -swing };
                lt.rotation = Quat::from_rotation_z(s);
            }
        }
    }
}

/// The heading (0 = +x, turning toward −z, as `Quat::from_rotation_y`)
/// that walks along world direction `v` (x, z).
fn heading_of(v: Vec2) -> f32 {
    (-v.y).atan2(v.x)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_has_a_body_and_legs() {
        for k in Kind::ALL {
            let body = body_mesh(k);
            let leg = leg_mesh(k);
            assert!(body.count_vertices() >= 48 && leg.count_vertices() == 24, "{k:?}");
            // Feet on the ground: the legs reach y 0 from the hip.
            let (_, len, _) = k.size();
            let Some(bevy::render::mesh::VertexAttributeValues::Float32x3(p)) = leg.attribute(Mesh::ATTRIBUTE_POSITION) else { panic!() };
            let low = p.iter().map(|v| v[1]).fold(f32::MAX, f32::min);
            assert!((low + len).abs() < 1e-5, "{k:?}");
        }
    }

    #[test]
    fn heading_and_direction_agree() {
        // Walking along a heading moves along its direction, so a shy
        // animal's turn faces away.
        for away in [Vec2::X, Vec2::Y, Vec2::NEG_X, Vec2::new(1.0, -1.0).normalize()] {
            let h = heading_of(away);
            let dir = Vec2::new(h.cos(), -h.sin());
            assert!(dir.distance(away) < 1e-5, "{away}: {dir}");
        }
    }
}
