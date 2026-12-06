//! Sound (`docs/sound.md`): every sound made procedurally, no files. One
//! endless mono source, [`Synth`], mixes the ambience layers (rain, wind,
//! birds by day, crickets by night, drips in caves) at levels the game sets
//! through atomics, and plays one-shots (steps, digging, building, splashes,
//! torches, felling) queued by [`Sfx::play`]. Levels are eased in the synth,
//! so the game can set them once a frame without clicks.
//!
//! M mutes. Off in scripted runs (screenshots, flights) unless
//! `BEVY_VERSE_SOUND=1`; `BEVY_VERSE_SOUND=0` silences it anywhere.

use std::sync::{
    atomic::{AtomicBool, AtomicU32, Ordering},
    Arc, Mutex,
};
use std::time::Duration;

use bevy::{
    audio::{AddAudioSource, Decodable, Source},
    prelude::*,
};

use crate::voxel_terrain::{
    animals::{Animal, Kind},
    isosurface::{Material, ISO},
    player::Player,
    render::{cave::Underground, daylight::DayCycle, weather::Weather, MainCamera},
    water::render::WaterField,
    world::terrain::Terrain,
};

pub const RATE: u32 = 44_100;
/// Samples between reads of the levels and the queue.
const BLOCK: u32 = 256;
/// Overall loudness, before the soft clip.
const MASTER: f32 = 0.55;
/// Distance walked per step.
const STRIDE: f32 = 1.7;
/// The fewest seconds between two of a held action's sounds (digging,
/// building, pouring).
const HELD_GAP: f32 = 0.22;

/// The ambience layers, in [`Shared::levels`].
#[derive(Clone, Copy)]
pub enum Layer {
    Rain = 0,
    Wind,
    Birds,
    Crickets,
    Drips,
    /// Not a sound: how far the ear is under water (muffles everything).
    Under,
}
const LAYERS: usize = 6;

/// What a step sounds like.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ground {
    Soft,
    Hard,
    Crunch,
    Snow,
}

impl Ground {
    pub fn of(material: Material) -> Self {
        match material {
            Material::Stone | Material::DeepStone => Ground::Hard,
            Material::Sand | Material::Gravel => Ground::Crunch,
            Material::Snow => Ground::Snow,
            _ => Ground::Soft,
        }
    }
}

/// One-shot sounds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shot {
    Step(Ground),
    Stroke,
    Splash,
    Dig,
    Build,
    Pour,
    Torch,
    Fell,
    /// An animal's call, at a loudness (by distance).
    Call(Kind, f32),
    /// Thunder, after a delay (seconds), at a loudness.
    Thunder(f32, f32),
}

impl Shot {
    /// Index for the held-action throttle.
    fn slot(self) -> usize {
        match self {
            Shot::Step(_) => 0,
            Shot::Stroke => 1,
            Shot::Splash => 2,
            Shot::Dig => 3,
            Shot::Build => 4,
            Shot::Pour => 5,
            Shot::Torch => 6,
            Shot::Fell => 7,
            Shot::Call(..) => 8,
            Shot::Thunder(..) => 9,
        }
    }
}

/// What the game and the synth share.
#[derive(Default)]
pub struct Shared {
    levels: [AtomicU32; LAYERS],
    queue: Mutex<Vec<Shot>>,
    muted: AtomicBool,
}

impl Shared {
    pub fn set(&self, layer: Layer, level: f32) {
        self.levels[layer as usize].store(level.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    fn level(&self, i: usize) -> f32 {
        f32::from_bits(self.levels[i].load(Ordering::Relaxed))
    }
}

/// The game's handle on the sound.
#[derive(Resource, Clone)]
pub struct Sfx {
    pub shared: Arc<Shared>,
    /// When each kind of shot last played (game time), for [`Sfx::held`].
    last: [f32; 10],
}

impl Sfx {
    pub fn play(&self, shot: Shot) {
        if self.shared.muted.load(Ordering::Relaxed) {
            return;
        }
        if let Ok(mut q) = self.shared.queue.lock() {
            if q.len() < 32 {
                q.push(shot);
            }
        }
    }

    /// A shot for an action held down, at most every [`HELD_GAP`].
    pub fn held(&mut self, shot: Shot, now: f32) {
        let i = shot.slot();
        if now - self.last[i] >= HELD_GAP || now < self.last[i] {
            self.last[i] = now;
            self.play(shot);
        }
    }
}

/// The asset `AudioPlayer` plays: hands the shared state to a new [`Synth`].
#[derive(Asset, TypePath, Clone)]
pub struct Ambience {
    shared: Arc<Shared>,
}

impl Decodable for Ambience {
    type DecoderItem = f32;
    type Decoder = Synth;

    fn decoder(&self) -> Synth {
        Synth::new(self.shared.clone())
    }
}

// --- the synth ---------------------------------------------------------

struct Rng(u32);

impl Rng {
    fn next(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
    /// Uniform in 0..1.
    fn unit(&mut self) -> f32 {
        (self.next() >> 8) as f32 / (1u32 << 24) as f32
    }
    /// Uniform in -1..1.
    fn white(&mut self) -> f32 {
        self.unit() * 2.0 - 1.0
    }
    fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.unit()
    }
}

/// A sound playing out: a swept sine and filtered noise under one
/// envelope, possibly repeated (bird calls).
struct Voice {
    /// Seconds into the current note.
    t: f32,
    /// Note length, seconds.
    len: f32,
    /// Sine from `f0` to `f1` Hz over the note.
    f0: f32,
    f1: f32,
    phase: f32,
    tone: f32,
    /// Noise amount and its one-pole low-pass coefficient (0..1, higher
    /// brighter); `bright` subtracts a slower low-pass (hiss, no rumble).
    noise: f32,
    lp: f32,
    bright: bool,
    lp1: f32,
    lp2: f32,
    /// Envelope: `true` a bump (sin), else a hit (fast attack, exp decay).
    bump: bool,
    /// Noise gated in grains (gravel, snow crunch): grain chance per sample.
    grains: f32,
    gate: f32,
    gain: f32,
    /// Second and third harmonics (voices: lowing, bleating), and a tremolo
    /// rate (Hz; a bleat's waver).
    harm: f32,
    trem: f32,
    /// Notes still to come after this one, and the silence between.
    repeats: u32,
    gap: f32,
    wait: f32,
}

impl Voice {
    fn hit(len: f32, f0: f32, f1: f32, tone: f32, noise: f32, lp: f32, gain: f32) -> Self {
        Voice {
            t: 0.0,
            len,
            f0,
            f1,
            phase: 0.0,
            tone,
            noise,
            lp,
            bright: false,
            lp1: 0.0,
            lp2: 0.0,
            bump: false,
            grains: 0.0,
            gate: 1.0,
            gain,
            harm: 0.0,
            trem: 0.0,
            repeats: 0,
            gap: 0.0,
            wait: 0.0,
        }
    }

    /// The next sample, or `None` when done.
    fn sample(&mut self, rng: &mut Rng) -> Option<f32> {
        let dt = 1.0 / RATE as f32;
        if self.wait > 0.0 {
            self.wait -= dt;
            return Some(0.0);
        }
        if self.t >= self.len {
            if self.repeats == 0 {
                return None;
            }
            self.repeats -= 1;
            self.t = 0.0;
            self.wait = self.gap;
            // Each call a little different.
            let k = rng.range(0.9, 1.12);
            self.f0 *= k;
            self.f1 *= k;
            return Some(0.0);
        }
        let x = self.t / self.len;
        let env = if self.bump {
            (std::f32::consts::PI * x).sin()
        } else {
            (1.0 - (-self.t * 900.0).exp()) * (-5.0 * x).exp() * (1.0 - x)
        };
        let f = self.f0 + (self.f1 - self.f0) * x;
        self.phase = (self.phase + f * dt).fract();
        let a = self.phase * std::f32::consts::TAU;
        let mut s = self.tone * (a.sin() + self.harm * (0.5 * (2.0 * a).sin() + 0.3 * (3.0 * a).sin()));
        if self.trem > 0.0 {
            s *= 0.55 + 0.45 * (self.t * self.trem * std::f32::consts::TAU).sin();
        }
        if self.noise > 0.0 {
            let w = rng.white();
            self.lp1 += (w - self.lp1) * self.lp;
            let mut n = self.lp1;
            if self.bright {
                self.lp2 += (self.lp1 - self.lp2) * 0.05;
                n = self.lp1 - self.lp2;
            }
            if self.grains > 0.0 {
                if rng.unit() < self.grains {
                    self.gate = rng.range(0.3, 1.0);
                }
                self.gate *= 0.995;
                n *= self.gate;
            }
            s += self.noise * n;
        }
        self.t += dt;
        Some(s * env * self.gain)
    }
}

fn shot_voice(shot: Shot, rng: &mut Rng) -> Voice {
    let k = rng.range(0.92, 1.08);
    match shot {
        Shot::Step(ground) => {
            let mut v = match ground {
                Ground::Soft => Voice::hit(0.09, 120.0 * k, 70.0, 0.25, 1.6, 0.12, 0.35),
                Ground::Hard => Voice::hit(0.06, 300.0 * k, 180.0, 0.25, 1.2, 0.45, 0.35),
                Ground::Crunch => Voice::hit(0.13, 100.0, 80.0, 0.1, 1.6, 0.5, 0.35),
                Ground::Snow => Voice::hit(0.16, 90.0, 60.0, 0.1, 1.8, 0.25, 0.3),
            };
            if matches!(ground, Ground::Crunch | Ground::Snow) {
                v.grains = 0.004;
                v.gate = 0.0;
            }
            v
        }
        Shot::Stroke => {
            let mut v = Voice::hit(0.25, 400.0, 250.0, 0.05, 1.4, 0.3, 0.3);
            v.bright = true;
            v.bump = true;
            v
        }
        Shot::Splash => {
            let mut v = Voice::hit(0.55, 300.0, 120.0, 0.1, 2.0, 0.4, 0.5);
            v.bright = true;
            v
        }
        Shot::Dig => Voice::hit(0.16, 95.0 * k, 45.0, 0.9, 1.0, 0.08, 0.55),
        Shot::Build => Voice::hit(0.11, 150.0 * k, 95.0, 0.8, 0.6, 0.15, 0.5),
        Shot::Pour => {
            let mut v = Voice::hit(0.3, 600.0, 500.0, 0.0, 1.5, 0.35, 0.25);
            v.bright = true;
            v.bump = true;
            v
        }
        Shot::Torch => {
            let mut v = Voice::hit(0.22, 80.0, 60.0, 0.2, 1.6, 0.2, 0.45);
            v.bump = true;
            v
        }
        Shot::Fell => {
            let mut v = Voice::hit(0.5, 210.0, 70.0, 0.7, 1.4, 0.3, 0.6);
            v.grains = 0.002;
            v
        }
        Shot::Thunder(delay, loud) => {
            // A deep rumble, crackling at first.
            let mut v = Voice::hit(rng.range(2.5, 4.0), 55.0, 30.0, 0.25, 9.0, 0.012, 0.9 * loud.clamp(0.0, 1.0));
            v.grains = 0.0015;
            v.wait = delay;
            v
        }
        Shot::Call(kind, loud) => {
            let mut v = match kind {
                Kind::Cow => Voice::hit(1.1, 125.0 * k, 92.0 * k, 1.0, 0.15, 0.05, 0.22),
                Kind::Sheep => {
                    let mut v = Voice::hit(0.7, 330.0 * k, 285.0 * k, 1.0, 0.1, 0.1, 0.16);
                    v.trem = 7.0;
                    v
                }
                Kind::Pig => {
                    let mut v = Voice::hit(0.14, 190.0 * k, 140.0 * k, 1.0, 0.6, 0.2, 0.24);
                    v.repeats = rng.range(1.0, 3.0) as u32;
                    v.gap = 0.08;
                    v
                }
                Kind::Chicken => {
                    // Clucks: short, high, a few in a row.
                    let mut v = Voice::hit(0.06, 820.0 * k, 600.0 * k, 1.0, 0.3, 0.15, 0.12);
                    v.repeats = rng.range(2.0, 5.0) as u32;
                    v.gap = 0.11;
                    v
                }
            };
            v.bump = !matches!(kind, Kind::Pig | Kind::Chicken);
            v.harm = 1.0;
            v.gain *= loud.clamp(0.0, 1.0);
            v
        }
    }
}

/// The endless mixer.
pub struct Synth {
    shared: Arc<Shared>,
    rng: Rng,
    /// Eased levels, toward the shared ones.
    levels: [f32; LAYERS],
    count: u32,
    voices: Vec<Voice>,
    // Rain: hiss from two low-passes.
    rain1: f32,
    rain2: f32,
    // Wind: brown noise, low-passed, swelling in gusts.
    brown: f32,
    wind_lp: f32,
    gust: f32,
    gust_to: f32,
    // Crickets: two, each a chirp of pulses every so often.
    cricket: [(f32, f32, f32); 2],
    master: f32,
    /// The output low-passed, for under water.
    muffled: f32,
}

impl Synth {
    pub fn new(shared: Arc<Shared>) -> Self {
        Synth {
            shared,
            rng: Rng(0x9e37_79b9),
            levels: [0.0; LAYERS],
            count: 0,
            voices: Vec::new(),
            rain1: 0.0,
            rain2: 0.0,
            brown: 0.0,
            wind_lp: 0.0,
            gust: 0.5,
            gust_to: 0.5,
            // (time to the next chirp, pitch, phase)
            cricket: [(0.3, 4400.0, 0.0), (0.7, 4900.0, 0.0)],
            master: 0.0,
            muffled: 0.0,
        }
    }

    /// Reads the levels and the queue, and starts ambient calls.
    fn block(&mut self) {
        let muted = self.shared.muted.load(Ordering::Relaxed);
        self.master = if muted { 0.0 } else { MASTER };
        // Ease each level over about half a second.
        for i in 0..LAYERS {
            let to = self.shared.level(i);
            self.levels[i] += (to - self.levels[i]) * 0.012;
        }
        if let Ok(mut q) = self.shared.queue.try_lock() {
            for shot in q.drain(..) {
                if self.voices.len() < 24 {
                    let v = shot_voice(shot, &mut self.rng);
                    self.voices.push(v);
                }
            }
        }
        let secs = BLOCK as f32 / RATE as f32;
        // Bird calls: a few chirps swept up or down, now and then.
        let birds = self.levels[Layer::Birds as usize];
        if birds > 0.01 && self.rng.unit() < birds * 0.35 * secs && self.voices.len() < 24 {
            let f0 = self.rng.range(2400.0, 4600.0);
            let f1 = f0 * self.rng.range(0.7, 1.5);
            let mut v = Voice::hit(self.rng.range(0.05, 0.12), f0, f1, 1.0, 0.0, 0.0, self.rng.range(0.08, 0.2) * birds);
            v.bump = true;
            v.repeats = self.rng.range(1.0, 6.0) as u32;
            v.gap = self.rng.range(0.03, 0.12);
            self.voices.push(v);
        }
        // Drips in caves: a rising plink and its echo.
        let drips = self.levels[Layer::Drips as usize];
        if drips > 0.01 && self.rng.unit() < drips * 0.6 * secs && self.voices.len() < 24 {
            let f = self.rng.range(700.0, 1300.0);
            let g = self.rng.range(0.12, 0.24) * drips;
            let mut v = Voice::hit(0.05, f, f * 1.8, 1.0, 0.0, 0.0, g);
            v.repeats = 2;
            v.gap = 0.11;
            self.voices.push(v);
        }
        // Gusts: a slow random walk.
        if self.rng.unit() < secs * 0.3 {
            self.gust_to = self.rng.range(0.25, 1.0);
        }
    }

    fn mix(&mut self) -> f32 {
        if self.count.is_multiple_of(BLOCK) {
            self.block();
        }
        self.count = self.count.wrapping_add(1);
        let dt = 1.0 / RATE as f32;
        let mut out = 0.0;

        let rain = self.levels[Layer::Rain as usize];
        if rain > 0.002 {
            let w = self.rng.white();
            self.rain1 += (w - self.rain1) * 0.5;
            self.rain2 += (self.rain1 - self.rain2) * 0.04;
            out += (self.rain1 - self.rain2) * 0.45 * rain;
            // Drops on leaves and ground.
            if self.rng.unit() < rain * 0.0015 && self.voices.len() < 24 {
                let f = self.rng.range(1800.0, 5000.0);
                self.voices.push(Voice::hit(0.012, f, f * 0.8, 1.0, 0.0, 0.0, self.rng.range(0.02, 0.08) * rain));
            }
        }

        let wind = self.levels[Layer::Wind as usize];
        if wind > 0.002 {
            self.gust += (self.gust_to - self.gust) * 0.00003;
            self.brown = (self.brown + self.rng.white() * 0.02) * 0.999;
            // Brighter as it blows harder.
            self.wind_lp += (self.brown - self.wind_lp) * (0.02 + 0.06 * self.gust);
            out += self.wind_lp * 0.8 * wind * self.gust;
        }

        let crickets = self.levels[Layer::Crickets as usize];
        if crickets > 0.002 {
            for c in &mut self.cricket {
                c.0 -= dt;
                if c.0 < -0.12 {
                    c.0 = self.rng.range(0.35, 0.9);
                }
                if c.0 < 0.0 {
                    // Three pulses in 0.12 s.
                    let p = (-c.0 / 0.04).fract();
                    let pulse = (std::f32::consts::PI * (p / 0.6).min(1.0)).sin().max(0.0);
                    c.2 = (c.2 + c.1 * dt).fract();
                    out += (c.2 * std::f32::consts::TAU).sin() * pulse * 0.055 * crickets;
                }
            }
        }

        let rng = &mut self.rng;
        self.voices.retain_mut(|v| match v.sample(rng) {
            Some(s) => {
                out += s;
                true
            }
            None => false,
        });

        // Under water: only the low end gets through.
        let under = self.levels[Layer::Under as usize];
        self.muffled += (out - self.muffled) * 0.06;
        let out = out + (self.muffled * 1.3 - out) * under;
        (out * self.master).tanh()
    }
}

impl Iterator for Synth {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        Some(self.mix())
    }
}

impl Source for Synth {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> u16 {
        1
    }
    fn sample_rate(&self) -> u32 {
        RATE
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

// --- the game side -----------------------------------------------------

pub struct SoundPlugin;

impl Plugin for SoundPlugin {
    fn build(&self, app: &mut App) {
        let shared = Arc::new(Shared::default());
        shared.muted.store(!sound_on(), Ordering::Relaxed);
        app.add_audio_source::<Ambience>()
            .insert_resource(Sfx { shared, last: [f32::MIN; 10] })
            .init_resource::<Steps>()
            .add_systems(Startup, start_sound)
            .add_systems(Update, (toggle_sound, set_ambience, footsteps, animal_calls, thunder).run_if(crate::voxel_terrain::demo::world_ready));
    }
}

fn sound_on() -> bool {
    match std::env::var("BEVY_VERSE_SOUND").ok().as_deref() {
        Some("0") | Some("off") => false,
        Some(_) => true,
        None => std::env::var("BEVY_VERSE_SCREENSHOT").is_err() && std::env::var("BEVY_VERSE_FLY").is_err(),
    }
}

fn start_sound(mut commands: Commands, mut sources: ResMut<Assets<Ambience>>, sfx: Res<Sfx>) {
    let handle = sources.add(Ambience { shared: sfx.shared.clone() });
    commands.spawn((AudioPlayer(handle), PlaybackSettings::LOOP));
}

fn toggle_sound(keys: Res<ButtonInput<KeyCode>>, sfx: Res<Sfx>) {
    if keys.just_pressed(KeyCode::KeyM) {
        let m = &sfx.shared.muted;
        m.store(!m.load(Ordering::Relaxed), Ordering::Relaxed);
    }
}

pub fn muted(sfx: &Sfx) -> bool {
    sfx.shared.muted.load(Ordering::Relaxed)
}

/// The ambience levels from the weather, the time of day, the height and
/// how far underground the eye is.
fn set_ambience(
    sfx: Res<Sfx>,
    weather: Res<Weather>,
    cycle: Res<DayCycle>,
    under: Res<Underground>,
    cameras: Query<&GlobalTransform, MainCamera>,
    (field, terrain): (Option<Res<WaterField>>, Option<Res<Terrain>>),
) {
    let Ok(eye) = cameras.single() else { return };
    let y = eye.translation().y;
    let outside = 1.0 - under.eye;
    let falls = weather.shown();
    let rain = falls * (1.0 - weather.snow);
    let light = crate::voxel_terrain::render::daylight::light_at(cycle.t, 0.0);
    let (day, night) = (light.day, light.night);
    let calm = 1.0 - falls.min(1.0);
    let s = &sfx.shared;
    s.set(Layer::Rain, rain * outside);
    s.set(Layer::Wind, (0.12 + 0.55 * smooth(60.0, 400.0, y) + 0.35 * falls) * outside);
    s.set(Layer::Birds, day * calm * outside * (1.0 - weather.snow) * (1.0 - smooth(200.0, 450.0, y)));
    s.set(Layer::Crickets, night * calm * outside * (1.0 - weather.snow) * (1.0 - smooth(150.0, 350.0, y)));
    s.set(Layer::Drips, under.eye);
    let wet = match (&field, &terrain) {
        (Some(f), Some(t)) => {
            let local = eye.translation() - t.origin().as_vec3();
            local.cmpge(Vec3::ZERO).all() && local.cmplt(f.dims().as_vec3()).all() && f.value_at(local) > 0.0
        }
        _ => false,
    };
    s.set(Layer::Under, if wet { 1.0 } else { 0.0 });
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Distance walked or swum since the last step, and whether it swam.
#[derive(Resource, Default)]
struct Steps {
    walked: f32,
    swimming: bool,
}

fn footsteps(time: Res<Time>, mut steps: ResMut<Steps>, sfx: Res<Sfx>, terrain: Res<Terrain>, players: Query<&Player>) {
    let Ok(p) = players.single() else { return };
    let dt = time.delta_secs().min(0.1);
    if p.swimming && !steps.swimming && p.velocity.y < -2.0 {
        sfx.play(Shot::Splash);
    }
    steps.swimming = p.swimming;
    let speed = p.velocity.xz().length();
    if !(p.grounded || p.swimming) || speed < 0.5 {
        // A step as soon as it moves again.
        steps.walked = STRIDE * 0.7;
        return;
    }
    steps.walked += speed * dt;
    let stride = if p.swimming { STRIDE * 1.4 } else { STRIDE };
    if steps.walked >= stride {
        steps.walked -= stride;
        sfx.play(if p.swimming { Shot::Stroke } else { Shot::Step(Ground::of(underfoot(&terrain, p.feet))) });
    }
}

/// Now and then an animal near the eye calls (about every 20 s each),
/// quieter with distance.
fn animal_calls(time: Res<Time>, mut rng: Local<u32>, sfx: Res<Sfx>, animals: Query<&Animal>, cameras: Query<&GlobalTransform, MainCamera>) {
    let Ok(eye) = cameras.single() else { return };
    let eye = eye.translation();
    let chance = time.delta_secs().min(0.1) / 20.0;
    for a in &animals {
        *rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        if ((*rng >> 8) as f32 / (1u32 << 24) as f32) < chance {
            let d = a.feet.distance(eye);
            if d < HEARD {
                sfx.play(Shot::Call(a.kind, 1.0 - d / HEARD));
            }
        }
    }
}

/// Thunder after each lightning strike, a second to four later (as if
/// 0.3-1.4 km off), quieter underground.
fn thunder(mut heard: Local<Option<u32>>, mut rng: Local<u32>, sfx: Res<Sfx>, weather: Res<Weather>, under: Res<Underground>) {
    let seen = *heard.get_or_insert(weather.bolts);
    if weather.bolts != seen {
        *heard = Some(weather.bolts);
        *rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let delay = 1.0 + 3.0 * (*rng >> 8) as f32 / (1u32 << 24) as f32;
        sfx.play(Shot::Thunder(delay, (1.2 - delay * 0.15) * (1.0 - 0.7 * under.eye)));
    }
}

/// How far an animal's call carries.
const HEARD: f32 = 45.0;

/// The material of the solid sample nearest under `feet` (world).
fn underfoot(terrain: &Terrain, feet: Vec3) -> Material {
    let local = (feet - terrain.origin().as_vec3()).round().as_ivec3();
    for dy in 0..3 {
        for d in [IVec3::ZERO, IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z] {
            if let Some(s) = terrain.get_i(local + d - IVec3::Y * dy) {
                if s.density() > ISO {
                    return s.material();
                }
            }
        }
    }
    Material::Grass
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(synth: &mut Synth, secs: f32) -> (f32, f32) {
        let n = (secs * RATE as f32) as usize;
        let (mut peak, mut sum) = (0.0f32, 0.0f32);
        for _ in 0..n {
            let s = synth.next().unwrap();
            assert!(s.is_finite());
            peak = peak.max(s.abs());
            sum += s * s;
        }
        (peak, (sum / n as f32).sqrt())
    }

    #[test]
    fn silent_until_something_sounds() {
        let shared = Arc::new(Shared::default());
        let mut synth = Synth::new(shared);
        let (peak, _) = run(&mut synth, 1.0);
        assert_eq!(peak, 0.0);
    }

    #[test]
    fn every_layer_and_shot_sounds_and_stays_in_range() {
        let shared = Arc::new(Shared::default());
        for (i, layer) in [Layer::Rain, Layer::Wind, Layer::Birds, Layer::Crickets, Layer::Drips].into_iter().enumerate() {
            // (Under is a filter, not a sound.)
            let shared = Arc::new(Shared::default());
            shared.set(layer, 1.0);
            let mut synth = Synth::new(shared);
            let (peak, rms) = run(&mut synth, 6.0);
            assert!(peak <= 1.0 && rms > 1e-4, "layer {i}: peak {peak} rms {rms}");
        }
        let sfx = Sfx { shared: shared.clone(), last: [f32::MIN; 10] };
        let mut synth = Synth::new(shared);
        for shot in [Shot::Step(Ground::Soft), Shot::Step(Ground::Hard), Shot::Step(Ground::Crunch), Shot::Step(Ground::Snow), Shot::Stroke, Shot::Splash, Shot::Dig, Shot::Build, Shot::Pour, Shot::Torch, Shot::Fell, Shot::Call(Kind::Cow, 1.0), Shot::Call(Kind::Sheep, 1.0), Shot::Call(Kind::Pig, 1.0), Shot::Call(Kind::Chicken, 1.0), Shot::Thunder(0.2, 1.0)] {
            sfx.play(shot);
            let (peak, _) = run(&mut synth, 4.5);
            assert!(peak > 0.01 && peak <= 1.0, "{shot:?}: peak {peak}");
            // Every voice ends.
            assert!(synth.voices.is_empty(), "{shot:?} still playing");
        }
    }

    #[test]
    fn under_water_muffles() {
        let loud = |under: f32| {
            let shared = Arc::new(Shared::default());
            shared.set(Layer::Rain, 1.0);
            shared.set(Layer::Under, under);
            let mut synth = Synth::new(shared);
            run(&mut synth, 3.0).1
        };
        let (dry, wet) = (loud(0.0), loud(1.0));
        assert!(wet < dry * 0.6, "rain hiss {dry} under water {wet}");
    }

    #[test]
    fn muted_is_silent_and_held_actions_are_throttled() {
        let shared = Arc::new(Shared::default());
        shared.set(Layer::Rain, 1.0);
        shared.muted.store(true, Ordering::Relaxed);
        let mut sfx = Sfx { shared: shared.clone(), last: [f32::MIN; 10] };
        sfx.play(Shot::Dig);
        assert!(shared.queue.lock().unwrap().is_empty());
        let mut synth = Synth::new(shared.clone());
        assert_eq!(run(&mut synth, 1.0).0, 0.0);
        shared.muted.store(false, Ordering::Relaxed);
        for i in 0..10 {
            sfx.held(Shot::Dig, i as f32 * 0.05);
        }
        // At 0 and 0.25 only, in half a second.
        assert_eq!(shared.queue.lock().unwrap().len(), 2);
    }
}
