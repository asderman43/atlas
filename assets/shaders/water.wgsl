// Water: the water field, sphere-traced inside brick boxes (Enshrouded's
// way), then shaded toon-style.
//
// Each box is drawn by its back faces. A fragment traces the ray only
// through its own box, from where the ray enters it (or the camera) to the
// back face or the terrain behind, whichever is nearer. It counts only a
// crossing from air into water, so the bricks along a ray never draw the
// same surface twice, and a waterfall in front of a pool shows both. The
// hit's depth goes to `frag_depth`, so the terrain's depth cuts the surface
// exactly: that is the shoreline. Falling water is the exception: found
// just behind the terrain (`SKIN`), it is drawn on it, so a cliff's bumps
// don't punch holes through a waterfall lying against it.
//
// With the camera under water the trace looks for the way out instead, and
// draws the surface from below (`from_below`). Each pixel decides by where its
// ray leaves the near plane, and the overlay (one screen-covering triangle,
// the same material) fogs whatever a pixel sees through water.
//
// The field is a 3D texture, one texel per cell, sampled trilinearly:
// R is the density (s > 0 is water, in cells), G is 1 on falling water, B
// 1 under the sky (0 in a cave).
// Normals are its gradient, which is continuous inside a cell but kinks at
// cell faces: smooth water with a slight facet, in the terrain's style.
//
// Shading is deliberately simple and low-res: two light bands, wave lines
// scrolling on a 1/8-cell pixel lattice, a foam ring where the ground is
// just under the surface (from the depth prepass), white streaks running
// down falling water.

#import bevy_pbr::{
    mesh_functions,
    mesh_view_bindings::{view, globals, view_transmission_texture, view_transmission_sampler, clusterable_objects},
    clustered_forward,
    view_transformations::{depth_ndc_to_view_z, position_world_to_clip},
}
#ifdef DEPTH_PREPASS
#import bevy_pbr::prepass_utils
#endif

struct WaterUniform {
    sun: vec4<f32>,
    fog_colour: vec4<f32>,
    fog: vec4<f32>,
    dims: vec4<f32>,
    blend: vec4<f32>,
    // The field's cell 0 in the world: the window's origin.
    origin: vec4<f32>,
    // x: which pass this instance draws (BOXES, HIT, COMPOSITE; the overlay
    // is told by its brick).
    mode: vec4<f32>,
}

// The brick boxes, traced and shaded at full resolution.
const BOXES: f32 = 0.0;
// The boxes traced at reduced resolution by the water camera: only where
// the ray meets the surface (`hit_out`), no shading, no terrain depth.
const HIT: f32 = 2.0;
// A screen-covering triangle in the main view: shades the surface the
// water camera found (`hit_texture`) at full resolution, against the full
// resolution terrain depth, so shorelines stay sharp.
const COMPOSITE: f32 = 3.0;

@group(2) @binding(0) var<uniform> water: WaterUniform;
@group(2) @binding(1) var field_texture: texture_3d<f32>;
@group(2) @binding(2) var field_sampler: sampler;
// The field before the last update: blended toward `field_texture` over the
// update interval, so the water moves continuously, not in steps.
@group(2) @binding(3) var previous_texture: texture_3d<f32>;
// The water camera's output (COMPOSITE): per pixel, the distance along the
// ray to the surface as hi * 64 + lo (f16 holds both exactly enough), 1 if
// it was seen from under water, and 1 where there is a surface at all.
@group(2) @binding(4) var hit_texture: texture_2d<f32>;

// Edge of a brick box, in cells (`volume::BRICK`).
const BRICK: f32 = 8.0;
// Pattern texels per cell.
const PIXELS: f32 = 8.0;
// Trilinear interpolation of values in [-1, 1] changes by at most 2 per
// cell along an axis, so a step of |s| / 2 can't pass through a surface.
const STEP_SCALE: f32 = 0.5;
// The smallest step, in cells: thinner films than this may be missed. It
// grows with distance, where a cell is a few pixels.
const MIN_STEP: f32 = 0.06;
const MAX_STEPS: i32 = 96;
// How far past the terrain a waterfall is still drawn, in cells along the
// ray. A cliff's mesh bulges up to about half a cell out of the cells the
// sim calls open (QEF corners, the 1/4 snap), and a sheet lying against it
// would show the bulge as a hole (more along a slanting ray). Falling water found within this distance
// behind the terrain is drawn on the terrain instead: water running over
// the bump. Standing water never is, so a shore stays exactly where the
// terrain cuts the surface.
const SKIN: f32 = 0.6;

struct VertexIn {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
    // The box's brick: its min corner (`volume::ATTRIBUTE_BRICK`).
    @location(1) brick: vec3<f32>,
}

struct VertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) world_position: vec3<f32>,
    @location(1) @interpolate(flat) brick: vec3<f32>,
}

struct FragmentOut {
    @location(0) colour: vec4<f32>,
    @builtin(frag_depth) depth: f32,
}

@vertex
fn vertex(v: VertexIn) -> VertexOut {
    var out: VertexOut;
    // The under-water overlay: a screen-covering triangle at the near plane
    // (reverse z: depth 1).
    if (v.brick.x < -1e8) {
        out.position = vec4(v.position.xy, 1.0, 1.0);
        out.world_position = vec3(0.0);
        out.brick = v.brick;
        return out;
    }
    let world_from_local = mesh_functions::get_world_from_local(v.instance_index);
    let wp = mesh_functions::mesh_position_local_to_world(world_from_local, vec4(v.position, 1.0));
    out.world_position = wp.xyz;
    out.brick = v.brick;
    out.position = position_world_to_clip(wp.xyz);
    return out;
}

// The field at world position `p`: s (cells, > 0 in water), falling, and
// under the sky (0 in a cave).
fn field(p: vec3<f32>) -> vec3<f32> {
    let uv = (p - water.origin.xyz) / water.dims.xyz;
    var t = textureSampleLevel(field_texture, field_sampler, uv, 0.0);
    // The blend from the previous field, while it runs: a branch on
    // uniforms only, so the still water (most of the time) fetches once.
    // globals.time wraps every hour: a blend started before the wrap.
    var since = globals.time - water.blend.x;
    if (since < 0.0) {
        since += 3600.0;
    }
    let f = clamp(since * water.blend.y, 0.0, 1.0);
    if (f < 1.0) {
        t = mix(textureSampleLevel(previous_texture, field_sampler, uv, 0.0), t, f);
    }
    return vec3((t.r * 255.0 - 127.5) / 127.5, t.g, t.b);
}

fn hash(p: vec2<f32>) -> f32 {
    var h = bitcast<vec2<u32>>(vec2<i32>(p)) * vec2(1597334673u, 3812015801u);
    var n = (h.x ^ h.y) * 1597334673u;
    n = (n ^ (n >> 16u)) * 2246822519u;
    n = n ^ (n >> 13u);
    return f32(n) * (1.0 / 4294967295.0);
}

// Value noise.
fn noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash(i), hash(i + vec2(1.0, 0.0)), u.x), mix(hash(i + vec2(0.0, 1.0)), hash(i + vec2(1.0, 1.0)), u.x), u.y);
}

// Streak noise on a falling sheet at horizontal coordinate `u`, height
// `y`: narrow across, long down, scrolling down.
fn streaks(u: f32, y: f32, time: f32) -> f32 {
    let s1 = noise(vec2(u * 2.2, y * 0.12 + time * 1.7));
    let s2 = noise(vec2(u * 4.1 + 13.0, y * 0.2 + time * 2.6));
    return 0.6 * s1 + 0.4 * s2;
}

// Distance along the ray (unit `dir` from the camera) to the terrain in the
// depth prepass, or a far value.
fn scene_distance(frag: vec4<f32>, dir: vec3<f32>) -> f32 {
#ifdef DEPTH_PREPASS
    let scene = prepass_utils::prepass_depth(frag, 0u);
    if (scene > 0.0) {
        let forward = normalize(-view.world_from_view[2].xyz);
        return -depth_ndc_to_view_z(scene) / max(dot(dir, forward), 1e-4);
    }
#endif
    return 1e9;
}

// The world point on the near plane under pixel `frag`.
fn near_point(frag: vec4<f32>) -> vec3<f32> {
    let uv = (frag.xy - view.viewport.xy) / view.viewport.zw;
    let ndc = vec2(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let w = view.world_from_clip * vec4(ndc, 1.0, 1.0);
    return w.xyz / w.w;
}

// Under water at this pixel: where its ray leaves the near plane. Per pixel,
// so with the near plane cutting the surface each half is drawn as itself.
fn pixel_under(frag: vec4<f32>) -> bool {
    return field(near_point(frag)).x > 0.0;
}

// The water's colour seen through itself, and how far it takes to close in.
const MURK: vec3<f32> = vec3(0.012, 0.13, 0.22);
// Plain water: one flat, opaque blue for every surface (still, falling,
// seen from below), fogged with distance and dark in caves like the rock.
// False brings back the full shading. Must match `sea.wgsl`.
const PLAIN_WATER: bool = true;
const PLAIN_BLUE: vec3<f32> = vec3(0.05, 0.25, 0.6);
// Falling water, plain: paler, so a fall reads against the pool under it.
const PLAIN_FALL: vec3<f32> = vec3(0.42, 0.62, 0.85);
// Plain water's side faces (a stream's step, a fall's edge): one darker
// band, toon-style, so steps read; level water keeps PLAIN_BLUE exactly
// (the sea sheet's colour).
const PLAIN_SIDE: f32 = 0.72;

// Torches and the lantern on the plain water: the point lights of the
// pixel's cluster, Lambert on a level surface, in the units the plain colour
// is in (exposed like the PBR terrain). Same in `water.wgsl` and `sea.wgsl`.
fn point_glow(frag: vec2<f32>, p: vec3<f32>) -> vec3<f32> {
    let view_z = (view.view_from_world * vec4(p, 1.0)).z;
    let ranges = clustered_forward::unpack_clusterable_object_index_ranges(
        clustered_forward::fragment_cluster_index(frag, view_z, false));
    var sum = vec3(0.0);
    for (var i = ranges.first_point_light_index_offset; i < ranges.first_spot_light_index_offset; i++) {
        let light = &clusterable_objects.data[clustered_forward::get_clusterable_object_id(i)];
        let d = (*light).position_radius.xyz - p;
        let d2 = dot(d, d);
        let f = d2 * (*light).color_inverse_square_range.w;
        let fade = clamp(1.0 - f * f, 0.0, 1.0);
        let up = clamp(d.y * inverseSqrt(max(d2, 1e-4)), 0.0, 1.0);
        sum += (*light).color_inverse_square_range.rgb * fade * fade / max(d2, 1e-4) * up;
    }
    return sum * view.exposure / 3.14159265;
}
const MURK_CELLS: f32 = 6.0;
// Screen shift of refracted ground per unit of ripple tilt, in screen
// heights.
const REFRACT: f32 = 0.03;

// The overlay, in the transmissive pass (after the terrain, before the
// boxes): where a pixel's ray starts in water, the terrain it sees, fogged by
// the ray's length through water, at the terrain's own depth so the boxes
// still draw over it. The surface seen from below fogs itself the same way
// (`from_below`).
fn overlay(frag: vec4<f32>) -> FragmentOut {
    let cam = view.world_position;
    let start = near_point(frag);
    if (field(start).x <= 0.0) {
        discard;
    }
    let dir = normalize(start - cam);
    let t0 = length(start - cam);
    let t_end = min(scene_distance(frag, dir), t0 + 6.0 * MURK_CELLS);
    var t = t0;
    for (var i = 0; i < 128; i++) {
        let s = field(cam + dir * t).x;
        if (s <= 0.0 || t >= t_end) {
            break;
        }
        t = min(t + max(s * STEP_SCALE, MIN_STEP * (1.0 + t * 0.01)), t_end);
    }
    let scene = textureLoad(view_transmission_texture, vec2<i32>(frag.xy), 0).rgb;
    var out: FragmentOut;
    out.colour = vec4(mix(scene, MURK, murk(t - t0)), 1.0);
    out.depth = scene_depth(frag.xy);
    return out;
}

// How much of the water's own colour a length `l` of it shows.
fn murk(l: f32) -> f32 {
    return 1.0 - exp(-max(l, 0.0) / MURK_CELLS);
}

// The depth prepass at pixel `px` (0 = nothing, the far plane).
fn scene_depth(px: vec2<f32>) -> f32 {
#ifdef DEPTH_PREPASS
    return prepass_utils::prepass_depth(vec4(px, 0.0, 1.0), 0u);
#else
    return 0.0;
#endif
}

// World point `p` on screen: pixel position xy, NDC depth z.
fn to_screen(p: vec3<f32>) -> vec3<f32> {
    let clip = view.clip_from_world * vec4(p, 1.0);
    let ndc = clip.xyz / clip.w;
    let uv = vec2(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    return vec3(view.viewport.xy + uv * view.viewport.zw, ndc.z);
}

// Whether the terrain at pixel position `px` is under water (the field
// runs on into the ground under water, and is negative on dry ground).
fn under_water_at(px: vec2<f32>) -> bool {
    let d = scene_depth(floor(px) + 0.5);
    if (d <= 0.0) {
        return false;
    }
    let uv = (px - view.viewport.xy) / view.viewport.zw;
    let w = view.world_from_clip * vec4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, d, 1.0);
    return field(w.xyz / w.w).x > 0.0;
}

// The opaque scene's colour at pixel position `px`.
fn scene_colour(px: vec2<f32>) -> vec3<f32> {
    let uv = (px - view.viewport.xy) / view.viewport.zw;
    return textureSampleLevel(view_transmission_texture, view_transmission_sampler, uv, 0.0).rgb;
}

// The reflection from `p` along `r`: the terrain it meets on screen
// (marched against the depth prepass, in growing steps), else the sky.
fn reflection(p: vec3<f32>, r: vec3<f32>) -> vec3<f32> {
    var t = 0.4;
    for (var i = 0; i < 24; i++) {
        let q = to_screen(p + r * t);
        let inside = q.xy - view.viewport.xy;
        if (any(inside < vec2(0.0)) || any(inside >= view.viewport.zw) || q.z <= 0.0) {
            break;
        }
        let d = scene_depth(floor(q.xy) + 0.5);
        if (d > q.z) {
            // The terrain is in front of the ray here: a hit if only just
            // (not a ridge far in front that the ray passed behind).
            let gap = depth_ndc_to_view_z(d) - depth_ndc_to_view_z(q.z);
            if (gap < max(1.0, t * 0.25)) {
                // Fade toward the screen's edge, where the march gives out.
                let e = min(min(inside.x, view.viewport.z - inside.x), min(inside.y, view.viewport.w - inside.y));
                return mix(sky(r), scene_colour(q.xy), smoothstep(0.0, 40.0, e));
            }
            break;
        }
        t *= 1.3;
    }
    return sky(r);
}

@fragment
fn fragment(in: VertexOut) -> FragmentOut {
    if (in.brick.x < -1e8) {
        if (water.mode.x == COMPOSITE) {
            return composite(in.position);
        }
        return overlay(in.position);
    }
    let cam = view.world_position;
    let dir = normalize(in.world_position - cam);

    // This fragment's brick, in the world (boxes are in field cells,
    // placed at the window's origin).
    let lo = in.brick + water.origin.xyz;
    let inv = 1.0 / select(dir, vec3(1e-6), abs(dir) < vec3(1e-6));
    let ta = (lo - cam) * inv;
    let tb = (lo + BRICK - cam) * inv;
    let t_near = max(max(max(min(ta.x, tb.x), min(ta.y, tb.y)), min(ta.z, tb.z)), 0.0);
    // The exit from the same slab arithmetic the next brick uses for its
    // entry, not the rasterised back face: the two must agree to the bit,
    // or a surface right on the boundary is missed by both (a seam line).
    let t_exit = min(min(max(ta.x, tb.x), max(ta.y, tb.y)), max(ta.z, tb.z));
    let t_scene = scene_distance(in.position, dir);
    // Under water at this pixel, the trace looks for the way out instead:
    // the surface seen from below.
    let under = pixel_under(in.position);
    // `side * s` > 0 is the medium the ray is looking for.
    let side = select(1.0, -1.0, under);
    let t_far = min(t_exit, t_scene + select(SKIN, 0.0, under));
    if (t_near >= t_far) {
        discard;
    }

    // March: stop at the first sample on the far side of the surface.
    var t = t_near;
    var s = side * field(cam + dir * t).x;
    // Starting there already: the surface was in a brick in front.
    if (s > 0.0) {
        discard;
    }
    var t_prev = t;
    var hit = false;
    for (var i = 0; i < MAX_STEPS; i++) {
        t_prev = t;
        t = min(t + max(-s * STEP_SCALE, MIN_STEP * (1.0 + t * 0.01)), t_far);
        s = side * field(cam + dir * t).x;
        if (s > 0.0) {
            hit = true;
            break;
        }
        if (t >= t_far) {
            break;
        }
    }
    if (!hit) {
        discard;
    }
    // Refine between the last two samples: a few halvings, then where the
    // field crosses zero on the line between the bracket's ends (the field
    // is near linear over so short a span). Each sample is a texture fetch.
    var a = t_prev;
    var b = t;
    var sa = side * field(cam + dir * a).x;
    var sb = s;
    for (var i = 0; i < 3; i++) {
        let m = 0.5 * (a + b);
        let sm = side * field(cam + dir * m).x;
        if (sm > 0.0) {
            b = m;
            sb = sm;
        } else {
            a = m;
            sa = sm;
        }
    }
    let t_hit = mix(a, b, clamp(-sa / max(sb - sa, 1e-6), 0.0, 1.0));
    if (water.mode.x == HIT) {
        return hit_out(t_hit, under, cam + dir * t_hit);
    }
    // The boxes reach past the field (bricks round up: 248 for 243 cells),
    // where the clamped sampler runs the edge column's surface on flat.
    if (past_edge(cam, dir, t_hit)) {
        discard;
    }
    return shade(in.position, cam, dir, t_hit, t_scene, under);
}

// The water camera's pixel: where its ray met the surface (see
// `hit_texture`), and that point's depth, so the nearest box wins.
fn hit_out(t: f32, under: bool, p: vec3<f32>) -> FragmentOut {
    var out: FragmentOut;
    let hi = floor(t / 64.0);
    out.colour = vec4(hi, t - hi * 64.0, select(0.0, 1.0, under), 1.0);
    let clip = view.clip_from_world * vec4(p, 1.0);
    out.depth = clip.z / clip.w;
    return out;
}

// Still water's surface on the ray `dir` from `cam` near `t`: its field is
// the vertical distance to the surface, so step along the ray by it, twice
// (the bob makes it only near vertical). Returns the distance and how far
// off the surface it still is, in cells.
fn onto_surface(cam: vec3<f32>, dir: vec3<f32>, t: f32) -> vec2<f32> {
    let dy = select(min(dir.y, -0.05), max(dir.y, 0.05), dir.y > 0.0);
    var tr = t;
    var sr = field(cam + dir * t).x;
    let s0 = sr;
    for (var j = 0; j < 2; j++) {
        tr += clamp(sr / dy, -2.0, 2.0);
        sr = field(cam + dir * tr).x;
    }
    if (abs(sr) > abs(s0)) {
        return vec2(t, abs(s0));
    }
    return vec2(tr, abs(sr));
}

// Whether the surface at `t` on the ray is past the window's water: where
// the sea sheet starts (its hole is the window's samples, one past the
// field's cells), the sheet draws; it is drawn after the water and would
// blend over it a second time. At the sea's level that edge is where the ray
// meets the sheet's plane (the traced surface sits a little off it).
fn past_edge(cam: vec3<f32>, dir: vec3<f32>, t: f32) -> bool {
    let p = cam + dir * t;
    var edge = p.xz;
    if (abs(p.y - water.mode.y) < 1.0 && abs(dir.y) > 1e-4) {
        edge = cam.xz + dir.xz * ((water.mode.y - cam.y) / dir.y);
    }
    let lp = edge - water.origin.xz;
    return any(lp > water.dims.xz + 1.0) || any(lp < vec2(0.0));
}

// The main view's pixel `frag` from the water camera's: its surface,
// unless the terrain at this pixel is in front of it.
fn composite(frag: vec4<f32>) -> FragmentOut {
    let dims = vec2<f32>(textureDimensions(hit_texture));
    let uv = (frag.xy - view.viewport.xy) / view.viewport.zw;
    let at = uv * dims - 0.5;
    let base = vec2<i32>(floor(at));
    let cam = view.world_position;
    let dir = normalize(near_point(frag) - cam);
    // The 2 × 2 coarse texels round this pixel, nearest first: the first
    // whose distance puts this pixel's own ray on the surface (a texel's
    // ray is not quite this one: at a silhouette or the window's edge its
    // distance lands this ray in the air), moved onto it on this ray. A
    // falling sheet's field isn't a vertical distance, so falling water
    // takes the nearest texel as it is.
    let f = vec2<i32>(round(fract(at)));
    let order = array<vec2<i32>, 4>(f, vec2(1 - f.x, f.y), vec2(f.x, 1 - f.y), vec2(1) - f);
    var t_hit = -1.0;
    var under = false;
    var first = -1.0;
    var first_under = false;
    for (var k = 0; k < 4; k++) {
        let c = clamp(base + order[k], vec2(0), vec2<i32>(dims) - 1);
        let h = textureLoad(hit_texture, c, 0);
        if (h.w <= 0.0) {
            continue;
        }
        let t = h.x * 64.0 + h.y;
        if (first < 0.0) {
            first = t;
            first_under = h.z > 0.5;
        }
        let q = field(cam + dir * t);
        if (abs(q.x) < 0.3) {
            t_hit = select(t, onto_surface(cam, dir, t).x, q.y < 0.5);
            under = h.z > 0.5;
            break;
        }
    }
    if (t_hit < 0.0) {
        if (first > 0.0 && field(cam + dir * first).y > 0.5) {
            t_hit = first;
            under = first_under;
        } else {
            // None lands on it, as along the window's edge, where the
            // coarse rays leave the boxes: from the nearest texel's distance,
            // or where the ray meets the sea's level, onto the surface.
            var t0 = first;
            under = first_under;
            if (t0 < 0.0 && abs(dir.y) > 1e-4) {
                t0 = (water.mode.y - cam.y) / dir.y;
                under = cam.y < water.mode.y;
            }
            if (t0 > 0.0) {
                let r = onto_surface(cam, dir, t0);
                if (r.y < 0.3) {
                    t_hit = r.x;
                }
            }
        }
    }
    if (t_hit < 0.0) {
        discard;
    }
    if (past_edge(cam, dir, t_hit)) {
        discard;
    }
    let t_scene = scene_distance(frag, dir);
    if (t_hit > t_scene + select(SKIN, 0.0, under)) {
        discard;
    }
    return shade(frag, cam, dir, t_hit, t_scene, under);
}

// The surface at `t_hit` along the ray `dir` from `cam`, at pixel `frag`,
// shaded: `t_scene` is how far the terrain is, `under` whether the pixel
// looks out from under water.
// Plain water's colour at surface point `p`: PLAIN_BLUE on level water, a
// darker band on steep faces, paler where it falls.
fn plain(p: vec3<f32>) -> vec3<f32> {
    let e = 0.3;
    let grad = vec3(
        field(p + vec3(e, 0.0, 0.0)).x - field(p - vec3(e, 0.0, 0.0)).x,
        field(p + vec3(0.0, e, 0.0)).x - field(p - vec3(0.0, e, 0.0)).x,
        field(p + vec3(0.0, 0.0, e)).x - field(p - vec3(0.0, 0.0, e)).x,
    );
    let up = -normalize(grad + vec3(0.0, -1e-5, 0.0)).y;
    // Falling water is pale all over, ledge pools and splash included (the
    // field marks them falling): by slope, a fall's ledges came out blue.
    let flat = smoothstep(0.55, 0.7, abs(up));
    let falling = smoothstep(0.3, 0.7, field(p).y);
    return mix(PLAIN_BLUE * mix(PLAIN_SIDE, 1.0, flat), PLAIN_FALL, falling);
}

fn shade(frag: vec4<f32>, cam: vec3<f32>, dir: vec3<f32>, t_hit: f32, t_scene: f32, under: bool) -> FragmentOut {
    let p = cam + dir * t_hit;
    // Behind the terrain: only falling water, drawn on the terrain (SKIN).
    let behind = t_hit > t_scene;
    if (behind && field(p).y < 0.25) {
        discard;
    }
    let t_drawn = select(t_hit, t_scene * (1.0 - 1e-4), behind);
    if (PLAIN_WATER) {
        let drawn = cam + dir * t_drawn;
        return finish(plain(p) * (water.sun.w * mix(0.04, 1.0, smoothstep(0.1, 0.9, field(p).z)) + point_glow(frag.xy, drawn)), 1.0, drawn, t_drawn);
    }

    // Normal: the field's gradient points into the water.
    let e = 0.3;
    let grad = vec3(
        field(p + vec3(e, 0.0, 0.0)).x - field(p - vec3(e, 0.0, 0.0)).x,
        field(p + vec3(0.0, e, 0.0)).x - field(p - vec3(0.0, e, 0.0)).x,
        field(p + vec3(0.0, 0.0, e)).x - field(p - vec3(0.0, 0.0, e)).x,
    );
    var n = -normalize(grad + vec3(0.0, -1e-5, 0.0));
    if (dot(n, -dir) < 0.0) {
        n = -n;
    }
    let smooth_n = n;
    let falling = smoothstep(0.3, 0.7, field(p).y);

    if (under) {
        return from_below(frag, p, n, dir, t_drawn);
    }

    let time = globals.time;
    let sun = normalize(water.sun.xyz);

    // Enshrouded's material ramp by slope: waves on flat water, flow on a
    // gentle slope, white water on a steep one; falling water separately.
    let slope = 1.0 - clamp(n.y, 0.0, 1.0);
    let top = (1.0 - smoothstep(0.04, 0.2, slope)) * (1.0 - falling);
    let flowing = smoothstep(0.04, 0.2, slope) * (1.0 - smoothstep(0.35, 0.6, slope)) * (1.0 - falling);
    let rapids = smoothstep(0.35, 0.6, slope) * (1.0 - falling);

    // Vertical water depth under the hit: the ray's length through the
    // water times how steeply it looks down. A grazing view of a thin film
    // is long along the ray but still a thin film.
    // Not capped along the ray: the sea sheet (`sea.wgsl`) measures depth
    // the same way, so the two meet at the window's edge without a seam.
    let depth_behind = clamp(t_scene - t_hit, 0.0, 8.0);
    let depth = clamp(t_scene - t_hit, 0.0, 2000.0) * max(abs(dir.y), 0.05);

    // Pixel lattice for the patterns.
    let q = floor(p * PIXELS) / PIXELS;
    // How fine the pattern lattice is on screen. A pattern texel smaller
    // than a pixel or two (far away, or at a grazing angle) flickers as the
    // camera moves, so the thin patterns fade out by then.
    let fine = pattern_fade(t_drawn, dir, smooth_n);

    // Facets tilt the normal of still water: low-poly waves.
    let swells = swell_fade(t_drawn, dir) * top;
    n = normalize(mix(n, swell_normal(p.xz, time, vec2(0.0)), swells));

    // Toon light: three bands with soft edges, from the water's own
    // normal; the swells shade on top of them (`swell_shade`), or each
    // swell would flip between bands.
    let lambert = max(dot(smooth_n, sun), 0.0);
    let band = 0.62 + 0.2 * smoothstep(0.2, 0.26, lambert) + 0.18 * smoothstep(0.62, 0.68, lambert);

    let shallow = vec3(0.20, 0.62, 0.70);
    let deep = vec3(0.05, 0.27, 0.48);
    let depthy = smoothstep(0.3, 4.0, depth);
    var colour = mix(shallow, deep, depthy) * band * mix(1.0, swell_shade(n, sun), swells);
    // A thin film over the ground is nearly clear.
    var alpha = mix(0.55, 0.85, depthy) * mix(0.3, 1.0, smoothstep(0.05, 0.35, depth));


    // Flow lines scrolling downhill on sloped water.
    if (flowing > 0.01) {
        let down = normalize(-smooth_n.xz + vec2(1e-4));
        let along = dot(q.xz, down);
        let across = dot(q.xz, vec2(-down.y, down.x));
        let lane = floor(across * 3.0);
        let dash = step(0.72, fract(along * 0.5 - time * 1.4 + hash(vec2(lane, 1.0)))) * fine;
        colour = mix(colour, vec3(0.7, 0.9, 0.96), dash * 0.7 * flowing);
        alpha = max(alpha, mix(0.6, 0.85, dash) * flowing);
    }
    // White water on steep slopes.
    colour = mix(colour, vec3(0.86, 0.94, 0.98) * band, rapids * 0.8);
    alpha = max(alpha, 0.85 * rapids);

    // Sun glint, hard-edged: only swell slopes turned just so flash, so it
    // moves with the waves instead of whiting out the sun's whole
    // reflection.
    let glint = step(0.985, max(dot(reflect(dir, n), sun), 0.0)) * swells;
    colour += vec3(0.6) * glint;

    // The sky, reflected: more at grazing angles (Fresnel), in two hard
    // steps for the toon look; the reflected direction picks the sky's
    // gradient, so the horizon haze shows near the far shore.
    // Mostly the smooth normal: full ripples scatter the mirrored bank into
    // blotches; a quarter of them just waver it.
    let refl = reflect(dir, normalize(smooth_n + (n - smooth_n) * 0.6));
    let fresnel = pow(1.0 - max(dot(-dir, smooth_n), 0.0), 5.0);
    let mirror = 0.1 + 0.25 * smoothstep(0.18, 0.22, fresnel) + 0.25 * smoothstep(0.5, 0.54, fresnel);
    if (mirror * top > 0.01) {
        colour = mix(colour, reflection(p, refl), mirror * top);
    }
    alpha = max(alpha, mirror * top);

    // Foam ring where the ground comes up to the surface, wobbling: a band
    // at a vertical depth of about a quarter cell, so a film thinner than
    // that everywhere stays clear, and the foam traces the shore.
    let edge = 0.3 + 0.1 * noise(q.xz * 1.7 + time * 0.6);
    // Its edges soften to about a pixel's worth of depth, so a band seen
    // edge-on doesn't break into flickering dashes.
    let soft = clamp(pixel_size(t_drawn) * 0.5, 0.005, 0.06);
    let foam = smoothstep(-soft, soft, edge - depth) * smoothstep(-soft, soft, depth - (edge - 0.12)) * (1.0 - falling);
    colour = mix(colour, vec3(0.93, 0.97, 1.0), foam);
    alpha = max(alpha, 0.9 * foam);

    // Falling water: long white streaks running down over a pale, nearly
    // opaque body. The streaks are noise stretched along y, posterised, on
    // the pixel lattice, projected like a triplanar texture: one pattern
    // across x, one across z, blended by which way the sheet faces. (An
    // across coordinate taken from the normal turns over around a curved
    // sheet and tangles into a maze; one fixed direction smears where the
    // sheet faces along it.)
    if (falling > 0.05) {
        let wx = smooth_n.z * smooth_n.z;
        let wz = smooth_n.x * smooth_n.x;
        let along_x = streaks(q.x, q.y, time);
        let along_z = streaks(q.z + 41.0, q.y, time);
        let streak = step(0.56, (along_x * wx + along_z * wz) / max(wx + wz, 1e-3));
        let body = mix(vec3(0.6, 0.83, 0.92), vec3(0.95, 0.98, 1.0), streak);
        // Brighter where the sheet faces the sun, never dark.
        let lit = 0.85 + 0.15 * max(dot(smooth_n, sun), 0.0);
        colour = mix(colour, body * lit, falling);
        alpha = mix(alpha, mix(0.82, 0.95, streak), falling);
    }

    // In a cave (no sky over it), as dark as the rock round it.
    colour *= mix(0.04, 1.0, smoothstep(0.1, 0.9, field(p).z));
    // Distance fog, as the terrain gets it.
    var out = finish(colour, alpha, cam + dir * t_drawn, t_drawn);
    // Still water refracts: the ground under it is drawn from the opaque
    // scene, shifted by the ripples (more in deeper water), instead of
    // blended. Only to ground that is itself under water: a shift onto the
    // bank beyond, or onto terrain in front, keeps the straight view. Falling water blends as
    // before, so a pool seen through a waterfall still shows.
    if (falling < 0.05 && !behind) {
        let shift = (n.xz - smooth_n.xz) * REFRACT * smoothstep(0.0, 2.0, depth_behind);
        var px = frag.xy + shift * view.viewport.zw.y;
        if (!under_water_at(px)) {
            px = frag.xy;
        }
        out.colour = vec4(mix(scene_colour(px), out.colour.rgb, alpha), 1.0);
    }
    return out;
}

// Swells: two slow waves crossing tilt the normal of still water and the
// sea (shading only: the surface stays flat). Smooth, with no lattice, so
// no triangles or tiles show. Identical in `water.wgsl` and `sea.wgsl`:
// the two meet at the window's edge. On flowing water (`flow`, units a
// second) the main swell runs downstream.
const SWELL_AMP: f32 = 0.45;

fn swell_normal(xz: vec2<f32>, time: f32, flow: vec2<f32>) -> vec3<f32> {
    let speed = length(flow);
    let down = select(vec2(0.8, 0.6), flow / max(speed, 1e-4), speed > 0.01);
    let side = vec2(-0.5, 0.87);
    let a = cos(dot(xz, down) * 0.45 - time * (1.1 + speed * 0.45)) * 0.55 * 0.45;
    let b = cos(dot(xz, side) * 0.7 - time * 0.8) * 0.3 * 0.7;
    let g = SWELL_AMP * (a * down + b * side);
    return normalize(vec3(-g.x, 1.0, -g.y));
}

// 1 where the swells span plenty of pixels (`t` away, seen along `dir`),
// fading to 0 (flat water) before they shrink to a few and shimmer.
fn swell_fade(t: f32, dir: vec3<f32>) -> f32 {
    let on_surface = pixel_size(t) / max(abs(dir.y), 0.05);
    return 1.0 - smoothstep(0.15, 0.45, on_surface);
}

// How a swell's tilt shades it, on top of the toon bands: slopes facing the
// sun a little brighter, slopes turned away a little darker.
fn swell_shade(n: vec3<f32>, sun: vec3<f32>) -> f32 {
    return clamp(1.0 + 0.9 * (dot(n, sun) - sun.y), 0.75, 1.25);
}

// World size of a screen pixel at distance `t` along the view.
fn pixel_size(t: f32) -> f32 {
    return 2.0 * t / (view.clip_from_view[1][1] * view.viewport.w);
}

// 1 where pattern texels (1 / PIXELS cells) are comfortably bigger than a
// pixel on the surface (normal `n`, seen along `dir` from `t` away), fading
// to 0 as they shrink toward one.
fn pattern_fade(t: f32, dir: vec3<f32>, n: vec3<f32>) -> f32 {
    let on_surface = pixel_size(t) / max(abs(dot(dir, n)), 0.05);
    return 1.0 - smoothstep(0.6 / PIXELS, 1.2 / PIXELS, on_surface);
}

// The sky dome's gradient (`sky.wgsl`) in direction `d`: the fog colour at
// the horizon, deep blue at the zenith.
fn sky(d: vec3<f32>) -> vec3<f32> {
    let zenith = vec3(0.047, 0.188, 0.716);
    let horizon = water.fog_colour.rgb;
    let mid = mix(horizon, zenith, 0.55);
    let up = max(d.y, 0.0);
    return mix(mix(horizon, mid, smoothstep(0.0, 0.25, up)), zenith, smoothstep(0.25, 0.9, up));
}

// Fog, as the terrain gets it, and the depth of the drawn point.
fn finish(colour: vec3<f32>, alpha: f32, drawn: vec3<f32>, t: f32) -> FragmentOut {
    let fog = clamp((t - water.fog.x) / (water.fog.y - water.fog.x), 0.0, 1.0);
    var out: FragmentOut;
    out.colour = vec4(mix(colour, water.fog_colour.rgb, fog), alpha);
    let clip = view.clip_from_world * vec4(drawn, 1.0);
    out.depth = clip.z / clip.w;
    return out;
}

// The surface seen from under water, at `p` with normal `n` (toward the
// camera). Inside Snell's window (rays steeper than the critical angle,
// about 49 degrees from the normal) the sky shows through, bright and
// rippling; outside it the surface reflects the water below, a flat
// darker sheen. Toon-style: a hard edge between the two, no gradient.
fn from_below(frag: vec4<f32>, p: vec3<f32>, n: vec3<f32>, dir: vec3<f32>, t: f32) -> FragmentOut {
    if (PLAIN_WATER) {
        return finish(plain(p) * (water.sun.w * mix(0.04, 1.0, smoothstep(0.1, 0.9, field(p).z)) + point_glow(frag.xy, p)), 1.0, p, t);
    }
    let time = globals.time;
    let q = floor(p * PIXELS) / PIXELS;
    // A slow wobble on the window's edge (smooth, not on the lattice: a
    // lattice pattern there dithers the edge into grain).
    let r = noise(p.xz * 0.45 + vec2(time * 0.35, -time * 0.3)) - 0.5;
    // The window is taken from the normal leaned toward vertical: a hard
    // edge on the field's own normal turns its 8-bit wobble into grain.
    let up = normalize(mix(n, vec3(0.0, sign(n.y + 1e-6), 0.0), 0.8));
    let cos_i = dot(-dir, up) + r * 0.06;
    let window = smoothstep(0.645, 0.675, cos_i);
    let sky = vec3(0.62, 0.86, 0.95);
    let mirror = vec3(0.10, 0.40, 0.52);
    var colour = mix(mirror, sky, window);
    // Caustic-like bright lines in the window, on the pattern lattice.
    let w1 = noise(q.xz * 0.6 + vec2(time * 0.2, time * 0.13));
    let w2 = noise(q.xz * 0.8 - vec2(time * 0.15, -time * 0.18) + 9.0);
    let line = step(0.9, 1.0 - abs(w1 - w2) * 4.0);
    colour = mix(colour, vec3(0.9, 0.98, 1.0), line * 0.4 * window);
    // Outside the window the surface reflects everything: opaque.
    let alpha = mix(1.0, 0.75, window);
    // Seen through the water between: fogged like the terrain (`overlay`).
    let t0 = length(near_point(frag) - view.world_position);
    colour = mix(colour, MURK, murk(t - t0));
    return finish(colour, alpha, p, t);
}
