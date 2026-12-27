//! Light over the borders of chunks and torches', on a real card: held to the plain way
//! ([`super::plain`]) after digs, builds, torches, and chunks that come in any order.

use super::*;

/// Sky light (0 to 126) and torch light (0 to 15) of every vertex of level 0 near `at`, by where
/// it is.
fn near(app: &App, at: Vec3, within: f32) -> Vec<(NodeKey, Vec3, [u32; 6])> {
    let lod = app.world().resource::<TerrainLod>();
    let chunks: Vec<_> = lod.relightable().into_iter().filter(|c| c.0.level == 0 && c.0.distance(at) < within).collect();
    let ids: Vec<AssetId<Mesh>> = chunks.iter().map(|c| c.2[0].1).collect();
    let mut out = Vec::new();
    for ((key, ..), vertices) in chunks.iter().zip(read_back(app, &ids)) {
        let place = |v: &[u32; 6]| key.to_world(Vec3::from_array([0, 1, 2].map(|i| f32::from_bits(v[i]))));
        out.extend(vertices.iter().map(|v| (*key, place(v), *v)).filter(|v| v.1.distance(at) < within));
    }
    out
}

fn sky(v: &[u32; 6]) -> u8 {
    ((v[3] >> 24) as u8 as i8).unsigned_abs() - 1
}

fn torch(v: &[u32; 6]) -> u8 {
    (v[5] >> 28) as u8
}

/// Vertices two chunks share on their border have one light: how many there are, and how many of
/// them have some light but not all.
fn same_on_both_sides(app: &App, at: Vec3, what: &str) -> (usize, usize) {
    let mut first: HashMap<([u32; 3], u32), (NodeKey, [u32; 6])> = HashMap::default();
    let (mut shared, mut dim) = (0, 0);
    for (key, p, v) in near(app, at, 90.0) {
        let (other, had) = *first.entry((p.to_array().map(f32::to_bits), v[3] & 0xff_ffff)).or_insert((key, v));
        if other != key {
            shared += 1;
            dim += (1..126).contains(&sky(&v)) as usize;
            assert!(sky(&v).abs_diff(sky(&had)) <= 1 && torch(&v).abs_diff(torch(&had)) <= 1, "{what}: at {p}, {key:?} has sky {} and torch {}, {other:?} {} and {}", sky(&v), torch(&v), sky(&had), torch(&had));
        }
    }
    (shared, dim)
}

fn torches(app: &mut App, change: impl FnOnce(&mut Vec<Vec3>)) {
    change(&mut app.world_mut().resource_mut::<Torches>().0);
}

#[test]
fn a_relit_chunk_has_the_light_of_the_joined_world() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut app) = app() else { return };
    let card = app.world().resource::<RenderAdapterInfo>();
    eprintln!("on {} by {:?}", card.name, card.backend);
    start(&mut app, 150.0, 120.0);
    rest(&mut app, "built");
    let gen = app.world().resource::<TerrainLod>().gen.clone();
    let ground = |x: f32, z: f32| gen.shape(x, z).height;
    let mut suns = Suns::default();
    let mut check = |app: &mut App, what: &str| {
        rest(app, what);
        let found = compare(app, what, &mut suns);
        found.check(what);
        found
    };
    check(&mut app, "built");

    // A shaft and, 17 under the ground, a level tunnel from it over the border of chunks at 122,
    // then round a corner.
    let (x, z) = (114.0, 150.0);
    let floor = ground(x, z) - 17.0;
    assert!(floor > 8.0, "under the window: {floor}");
    for i in 0..8 {
        edit(&mut app, Vec3::new(x, floor + 3.0 * i as f32, z), 3.5, true);
    }
    for i in 0..13 {
        edit(&mut app, Vec3::new(x + 3.0 * i as f32, floor, z), 3.5, true);
    }
    let corner = Vec3::new(x + 36.0, floor, z);
    for i in 0..10 {
        edit(&mut app, corner + Vec3::Z * 3.0 * i as f32, 3.5, true);
    }
    let found = check(&mut app, "a shaft and a tunnel");
    assert!(found.over_borders > 100, "{found:?}");
    let (shared, dim) = same_on_both_sides(&app, Vec3::new(122.0, floor, z), "the tunnel");
    eprintln!("the tunnel: {shared} vertices on borders, {dim} of them dim");
    assert!(shared > 100 && dim > 10, "{shared} vertices on borders, {dim} dim");
    // Its end is farther than daylight goes.
    let end = corner + Vec3::Z * 24.0;
    let dark = near(&app, end, 6.0);
    assert!(dark.len() > 50 && dark.iter().all(|v| sky(&v.2) == 0 && torch(&v.2) == 0), "the tunnel's end is not black");

    // Another tunnel beside it, 2 units of rock between: no way from one to the other.
    let beyond = corner + Vec3::new(9.0, 0.0, 8.0);
    (0..4).for_each(|i| edit(&mut app, beyond + Vec3::Z * 3.0 * i as f32, 3.5, true));
    let at = corner + Vec3::new(0.0, -2.0, 9.0);
    torches(&mut app, |t| t.push(at));
    let found = check(&mut app, "a torch in it, and a closed cave beside");
    assert!(found.torch_lit > 200, "{found:?}");
    let by = near(&app, at, 4.0).iter().map(|v| torch(&v.2)).max();
    assert!(by >= Some(13), "beside the torch: {by:?}");
    let round = near(&app, corner - Vec3::X * 7.0, 5.0).iter().map(|v| torch(&v.2)).max();
    assert!(round >= Some(1), "round the corner: {round:?}");
    let wall = near(&app, beyond, 3.8);
    assert!(wall.len() > 20 && wall.iter().all(|v| torch(&v.2) == 0 && sky(&v.2) == 0), "light through the wall");
    same_on_both_sides(&app, corner, "the torch");

    // More than the 24 there could be, one on a border, one over the ground.
    torches(&mut app, |t| t.extend((0..40).map(|i| Vec3::new(40.0 + 5.0 * i as f32, ground(40.0 + 5.0 * i as f32, 122.0) + 0.25, 122.0))));
    check(&mut app, "forty more");
    torches(&mut app, |t| _ = t.remove(0));
    edit(&mut app, corner, 4.0, false);
    check(&mut app, "the first taken back, and the tunnel built shut");
    assert!(near(&app, at, 8.0).iter().all(|v| torch(&v.2) == 0), "a torch taken back still shines");
    // A roof far over the shaft: it is dark right under it.
    (0..49).for_each(|i| edit(&mut app, Vec3::new(x + (i % 7) as f32 * 5.0 - 15.0, floor + 52.0, z + (i / 7) as f32 * 5.0 - 15.0), 4.0, false));
    check(&mut app, "a roof high over the shaft");
    torches(&mut app, Vec::clear);
    let found = check(&mut app, "no torches");
    assert_eq!(found.torch_lit, 0);

    // Elsewhere and back: chunks go, and come in whatever order they are built.
    for (i, (dx, dz)) in [(500.0, 0.0), (120.0, 260.0), (336.0, 422.0), (0.0, 0.0)].into_iter().enumerate() {
        let eye = Vec3::new(150.0 + dx, ground(150.0 + dx, 120.0 + dz) + 15.0, 120.0 + dz);
        let mut camera = app.world_mut().query_filtered::<(&mut Transform, &mut GlobalTransform), With<Camera3d>>();
        for (mut t, mut g) in camera.iter_mut(app.world_mut()) {
            (*t, *g) = (Transform::from_translation(eye), GlobalTransform::from_translation(eye));
        }
        let found = check(&mut app, &format!("flown to place {i}"));
        // Overhangs by the borders of chunks.
        assert!(i != 2 || found.shaded > 10, "{found:?}");
    }

    let passes = &app.sub_app(RenderApp).world().resource::<spread::Lights>().passes;
    let (jobs, vertices, us) = passes.iter().fold((0, 0, 0.0), |s, p| (s.0 + p.0, s.1 + p.1, s.2 + p.2));
    eprintln!("{} passes, {jobs} jobs, {vertices} vertices; CPU {:.0} us a pass, {:.0} a job", passes.len(), us / passes.len() as f64, us / jobs as f64);
    let times: Vec<f64> = app.world().resource::<DiagnosticsStore>().iter().filter(|d| *d.path() == DiagnosticPath::from_components(["render", "light", "elapsed_gpu"])).flat_map(|d| d.values().copied()).collect();
    let of: usize = passes.iter().rev().take(times.len()).map(|p| p.0).sum();
    eprintln!("the card took {:.1} ms for the last {} passes of {of} jobs: {:.2} ms a job", times.iter().sum::<f64>(), times.len(), times.iter().sum::<f64>() / of as f64);
    let s = &app.world().resource::<TerrainLod>().relight.suns;
    eprintln!("{} chunks built, {} of them shaded by others, {} chunks again", s.built, s.lit_new, s.lit_again);
    let b = &app.world().resource::<TerrainLod>().relight.borders;
    eprintln!("{} chunks built, {} of them lit by the card, {} chunks again", b.built, b.lit_new, b.lit_again);
}
