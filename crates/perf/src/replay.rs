//! Replay: a recording's camera path and keys, played back so a real session
//! becomes a repeatable scenario (`ATLAS_REPLAY=dir` in the game).
//!
//! The format is the recording itself: `frames.csv` as the recorder writes
//! it, read by its header (so columns added later don't break it). Each
//! row gives the camera (`cam_x`, `cam_y`, `cam_z`, `cam_yaw`, `cam_pitch`),
//! the keys pressed that frame (`keys`, space-separated, as Bevy names them
//! without `Key`: `E`, `F5`, `Digit3`) and the keys held (`held`: the ones
//! that act while held, E and R). Times count from the first row in which
//! the world was playing, as a replay counts from its world being ready.
//!
//! A recording started mid-session (F8) holds what happened after it began
//! only: edits made before it aren't in the replay's fresh world.

/// The camera at a moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// Seconds since the world was playing.
    pub t: f64,
    pub pos: [f32; 3],
    /// Radians, as `EulerRot::YXZ` (the noclip camera's).
    pub yaw: f32,
    pub pitch: f32,
}

/// A recording to play back.
#[derive(Clone, Debug, Default)]
pub struct Track {
    pub poses: Vec<Pose>,
    /// Keys pressed for a frame: time, name.
    pub taps: Vec<(f64, String)>,
    /// Keys held: name, from, to.
    pub holds: Vec<(String, f64, f64)>,
}

impl Track {
    /// Reads a recording's `frames.csv`.
    pub fn from_frames_csv(text: &str) -> Result<Track, String> {
        let mut lines = text.lines();
        let header = split_csv(lines.next().ok_or("empty file")?);
        let col = |name: &str| header.iter().position(|h| h == name).ok_or(format!("no column {name}: a recording from before replay (it needs cam_yaw, cam_pitch, held)"));
        let (t, playing) = (col("t_s")?, col("playing")?);
        let (x, y, z, yaw, pitch) = (col("cam_x")?, col("cam_y")?, col("cam_z")?, col("cam_yaw")?, col("cam_pitch")?);
        let (keys, held) = (col("keys")?, col("held")?);
        let mut track = Track::default();
        let mut start = None;
        let mut open: Vec<(String, f64)> = Vec::new();
        let mut last_t = 0.0;
        for line in lines {
            let row = split_csv(line);
            let get = |i: usize| row.get(i).map(String::as_str).unwrap_or("");
            let num = |i: usize| get(i).parse::<f64>().ok();
            if get(playing) != "1" {
                continue;
            }
            let Some(at) = num(t) else { continue };
            let t0 = *start.get_or_insert(at);
            let at = at - t0;
            last_t = at;
            if let (Some(px), Some(py), Some(pz), Some(a), Some(b)) = (num(x), num(y), num(z), num(yaw), num(pitch)) {
                if [px, py, pz, a, b].iter().all(|v| v.is_finite()) {
                    track.poses.push(Pose { t: at, pos: [px as f32, py as f32, pz as f32], yaw: a as f32, pitch: b as f32 });
                }
            }
            for k in get(keys).split_whitespace() {
                track.taps.push((at, k.to_string()));
            }
            // Holds: a run of rows naming the key.
            let now: Vec<&str> = get(held).split_whitespace().collect();
            open.retain(|(k, from)| {
                let still = now.contains(&k.as_str());
                if !still {
                    track.holds.push((k.clone(), *from, at));
                }
                still
            });
            for k in now {
                if !open.iter().any(|(o, _)| o == k) {
                    open.push((k.to_string(), at));
                }
            }
        }
        for (k, from) in open {
            track.holds.push((k, from, last_t));
        }
        track.holds.sort_by(|a, b| a.1.total_cmp(&b.1));
        if track.poses.is_empty() {
            return Err("no playing frames with a camera".into());
        }
        Ok(track)
    }

    /// Seconds from the first pose to the last.
    pub fn duration(&self) -> f64 {
        self.poses.last().map_or(0.0, |p| p.t)
    }

    /// The camera at `t`, between the rows round it; the first pose before
    /// the start, `None` after the end.
    pub fn pose_at(&self, t: f64) -> Option<Pose> {
        let first = *self.poses.first()?;
        if t <= first.t {
            return Some(Pose { t, ..first });
        }
        let i = self.poses.partition_point(|p| p.t <= t);
        let (a, b) = (self.poses[i - 1], *self.poses.get(i)?);
        let f = if b.t > a.t { ((t - a.t) / (b.t - a.t)) as f32 } else { 1.0 };
        let lerp = |p: f32, q: f32| p + (q - p) * f;
        // Yaw the short way round.
        let tau = std::f32::consts::TAU;
        let dy = (b.yaw - a.yaw + std::f32::consts::PI).rem_euclid(tau) - std::f32::consts::PI;
        Some(Pose {
            t,
            pos: [lerp(a.pos[0], b.pos[0]), lerp(a.pos[1], b.pos[1]), lerp(a.pos[2], b.pos[2])],
            yaw: a.yaw + dy * f,
            pitch: lerp(a.pitch, b.pitch),
        })
    }
}

/// One CSV line's fields; quoted fields may hold commas (`keys`, `top_systems`).
pub fn split_csv(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => out.push(std::mem::take(&mut field)),
            c => field.push(c),
        }
    }
    out.push(field);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const CSV: &str = "frame,t_s,playing,top,cam_x,cam_y,cam_z,cam_yaw,cam_pitch,keys,held
1,0.5,0,\"a, b\",NaN,NaN,NaN,NaN,NaN,\"\",\"\"
2,1.0,1,\"\",0,10,0,3.0,0.1,\"\",\"\"
3,1.5,1,\"x, y\",10,10,0,-3.0,0.3,\"E\",\"E\"
4,2.0,1,\"\",20,10,0,-3.0,0.3,\"F5 Digit2\",\"E R\"
5,2.5,1,\"\",30,10,0,-3.0,0.3,\"\",\"R\"
";

    #[test]
    fn a_recording_reads_as_a_track() {
        let t = Track::from_frames_csv(CSV).unwrap();
        assert_eq!(t.poses.len(), 4);
        assert_eq!(t.poses[0].t, 0.0);
        assert_eq!(t.duration(), 1.5);
        assert_eq!(t.taps, vec![(0.5, "E".into()), (1.0, "F5".into()), (1.0, "Digit2".into())]);
        assert_eq!(t.holds, vec![("E".into(), 0.5, 1.5), ("R".into(), 1.0, 1.5)]);
    }

    #[test]
    fn poses_interpolate() {
        let t = Track::from_frames_csv(CSV).unwrap();
        let p = t.pose_at(0.25).unwrap();
        assert!((p.pos[0] - 5.0).abs() < 1e-5 && (p.pitch - 0.2).abs() < 1e-5);
        // 3.0 to -3.0 is the short way across ±π, not through 0.
        let tau = std::f32::consts::TAU;
        let mid = p.yaw.rem_euclid(tau);
        assert!((mid - std::f32::consts::PI).abs() < 0.01, "{mid}");
        assert_eq!(t.pose_at(-1.0).unwrap().pos, [0.0, 10.0, 0.0]);
        assert!(t.pose_at(1.6).is_none());
    }

    #[test]
    fn missing_columns_are_named() {
        let e = Track::from_frames_csv("frame,t_s,playing\n1,0,1\n").unwrap_err();
        assert!(e.contains("cam_x"), "{e}");
    }
}
