//! Where the cursor points: the window's raycast, or past it the
//! generator's height field refined in a small patch.

use crate::render::MainCamera;

use bevy::{prelude::*, window::CursorOptions};
use bevy::tasks::{block_on, futures_lite::future::poll_once, AsyncComputeTaskPool, Task};

use atlas_world::{edits::EditStore, generator::WorldGen, terrain::{brush_fits, Terrain, STRIDE}};

/// The cursor's ray, in world space: origin and direction.
pub(crate) fn cursor_ray(windows: &Query<(&Window, &CursorOptions)>, cameras: &Query<(&Camera, &GlobalTransform), MainCamera>) -> Option<(Vec3, Vec3)> {
    let (window, options) = windows.single().ok()?;
    // Scripted runs aim at the middle of the screen.
    let centre = Vec2::new(window.width(), window.height()) / 2.0;
    let cursor = if crate::play::camera::mouse_locked(options) {
        centre
    } else {
        window.cursor_position().or_else(|| crate::dev::config::config().press.as_ref().map(|_| centre))?
    };
    let (camera, transform) = cameras.single().ok()?;
    let ray = camera.viewport_to_world(transform, cursor).ok()?;
    Some((ray.origin, *ray.direction))
}

/// How far the cursor reaches, in world units.
pub(crate) const CURSOR_REACH: f32 = 1500.0;

/// Where a world ray first meets the generator's ground outside the box
/// `skip` (the window, whose own terrain answers there), up to `max` along
/// it: by its height field, so caves, overhangs and edits aside. A coarse
/// march, then bisection.
pub(crate) fn ground_hit(gen: &WorldGen, origin: Vec3, dir: Vec3, max: f32, skip: (Vec3, Vec3)) -> Option<f32> {
    let below = |t: f32| {
        let p = origin + dir * t;
        let inside = p.cmpge(skip.0).all() && p.cmplt(skip.1).all();
        !inside && p.y <= gen.shape(p.x, p.z).height
    };
    let step = 2.0;
    let mut t = 0.0;
    while t < max {
        if below(t + step) {
            let (mut a, mut b) = (t, t + step);
            for _ in 0..8 {
                let m = 0.5 * (a + b);
                if below(m) {
                    b = m;
                } else {
                    a = m;
                }
            }
            return Some(b);
        }
        t += step;
    }
    None
}

/// A patch of the world around a cursor hit beyond the window (generator
/// plus edits), kept while the cursor stays in it: the cursor hits and
/// edits it where the window's terrain doesn't reach.
///
/// A patch takes 100–350 ms to generate (more in a dev build), so it is
/// built on the async pool (`building`); until it lands the cursor has only
/// the window. Edits keep the patch in step (`copy_box`), never drop it.
#[derive(Resource, Default)]
pub(crate) struct FarPatch(pub(crate) Option<Terrain>, pub(crate) Option<(IVec3, Task<Terrain>)>);

/// Copies the samples of the world box `min..=max` from `from` into `to`
/// where both hold them: an edit made in one shown in the other.
pub(crate) fn copy_box(from: &Terrain, to: &mut Terrain, min: IVec3, max: IVec3) {
    let (fo, to_o) = (from.origin(), to.origin());
    let fd = IVec3::from_array(from.dims().map(|d| d as i32));
    let td = IVec3::from_array(to.dims().map(|d| d as i32));
    let lo = min.max(fo).max(to_o);
    let hi = max.min(fo + fd - 1).min(to_o + td - 1);
    for z in lo.z..=hi.z {
        for y in lo.y..=hi.y {
            for x in lo.x..=hi.x {
                let (f, t) = (IVec3::new(x, y, z) - fo, IVec3::new(x, y, z) - to_o);
                to.set(t.x as usize, t.y as usize, t.z as usize, from.get(f.x as usize, f.y as usize, f.z as usize));
            }
        }
    }
}

/// Chunks per side of a [`FarPatch`].
pub(crate) const PATCH_CHUNKS: u32 = 2;

/// What the cursor points at, if anything: the window's terrain, or the
/// far patch (built or kept around the hit), with the hit in that
/// terrain's local samples.
pub(crate) enum CursorHit {
    Window(Vec3),
    Far(Vec3),
}

impl CursorHit {
    /// Where it is in the world.
    pub(crate) fn world(&self, terrain: &Terrain, patch: &FarPatch) -> Vec3 {
        match self {
            CursorHit::Window(h) => *h + terrain.origin().as_vec3(),
            CursorHit::Far(h) => *h + patch.0.as_ref().expect("a far hit has its patch").origin().as_vec3(),
        }
    }
}

/// The largest brush (the dig's): a hit nearer the window's edge than it
/// reaches gets a patch round it too, or the window's edge would cut it off.
pub(crate) const LARGEST_BRUSH: f32 = 3.0;

#[allow(clippy::too_many_arguments)]
pub(crate) fn cursor_hit(
    windows: &Query<(&Window, &CursorOptions)>,
    cameras: &Query<(&Camera, &GlobalTransform), MainCamera>,
    terrain: &Terrain,
    gen: &WorldGen,
    edits: &EditStore,
    patch: &mut FarPatch,
) -> Option<(CursorHit, Vec3)> {
    let (origin, dir) = cursor_ray(windows, cameras)?;
    // The terrain works in window-local samples.
    let o = terrain.origin().as_vec3();
    let near = terrain.raycast(origin - o, dir, CURSOR_REACH);
    let near_t = near.map_or(CURSOR_REACH, |h| (h + o - origin).length());
    let dims = Vec3::from_array(terrain.dims().map(|d| d as f32));
    let t = match (ground_hit(gen, origin, dir, near_t, (o, o + dims)), near) {
        (Some(t), _) => t,
        (None, Some(h)) if !brush_fits(terrain, h, LARGEST_BRUSH) => near_t,
        (None, near) => return near.map(|h| (CursorHit::Window(h), dir)),
    };
    // Beyond the window or at its edge: a patch around the hit, the hit at least 32
    // samples in from its sides.
    let p = origin + dir * t;
    let chunk = ((p - 32.0) / STRIDE as f32).floor().as_ivec3();
    if patch.0.as_ref().map(|t| t.origin_chunk()) != Some(chunk) {
        // Landed: the edits laid over it here, so those made meanwhile count.
        if let Some((_, task)) = patch.1.as_mut().filter(|(c, _)| *c == chunk) {
            if let Some(mut t) = block_on(poll_once(task)) {
                edits.apply(&mut t);
                patch.0 = Some(t);
                patch.1 = None;
            }
        } else {
            let gen = gen.clone();
            let task = AsyncComputeTaskPool::get().spawn(async move {
                let mut t = Terrain::new_at(UVec3::splat(PATCH_CHUNKS), chunk);
                gen.generate(&mut t);
                t
            });
            patch.1 = Some((chunk, task));
        }
    }
    let patch = patch.0.as_ref().filter(|t| t.origin_chunk() == chunk);
    let Some(patch) = patch else {
        return near.map(|h| (CursorHit::Window(h), dir));
    };
    let po = patch.origin().as_vec3();
    let start = origin + dir * (t - 25.0).max(0.0);
    match patch.raycast(start - po, dir, 60.0) {
        Some(h) => Some((CursorHit::Far(h), dir)),
        None => near.map(|h| (CursorHit::Window(h), dir)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cursor reaches past the window: the height-field march finds the
    /// ground far away, skipping the window's box, and the patch built
    /// around it (as `cursor_hit` builds it) puts the exact hit beside it.
    #[test]
    fn the_cursor_reaches_past_the_window() {
        let gen = WorldGen::default();
        let window = (Vec3::ZERO, Vec3::new(244.0, 124.0, 244.0));
        let eye = Vec3::new(120.0, 160.0, 120.0);
        for target in [Vec2::new(700.0, 650.0), Vec2::new(-300.0, 400.0), Vec2::new(150.0, -500.0)] {
            let ground = Vec3::new(target.x, gen.shape(target.x, target.y).height, target.y);
            let dir = (ground - eye).normalize();
            let t = ground_hit(&gen, eye, dir, CURSOR_REACH, window).expect("no ground");
            let p = eye + dir * t;
            assert!((p.y - gen.shape(p.x, p.z).height).abs() < 0.5, "{p} is off the ground");
            assert!(t <= (ground - eye).length() + 0.5, "{p} is past the ground aimed at");
            let chunk = ((p - 32.0) / STRIDE as f32).floor().as_ivec3();
            let mut patch = Terrain::new_at(UVec3::splat(PATCH_CHUNKS), chunk);
            gen.generate(&mut patch);
            let po = patch.origin().as_vec3();
            let hit = patch.raycast(eye + dir * (t - 25.0) - po, dir, 60.0).expect("the patch misses") + po;
            assert!(hit.distance(p) < 3.0, "patch hit {hit}, height field {p}");
        }
        // Nothing but the window's box in reach: no far hit.
        let down = Vec3::new(0.0, -1.0, 0.0);
        assert_eq!(ground_hit(&gen, Vec3::new(120.0, 120.0, 120.0), down, 100.0, window), None);
    }
}
