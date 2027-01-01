//! A lap and the line it was driven on, to race against later (`ghost_laps` DNA).
//!
//! The line is the kart's place every `SAMPLE_MS`, so anyone's computer can check
//! that it could have been driven: as long as the lap time says, without jumps, and
//! back to where it began. That does not prove who or what drove it.
//!
//! The integrity zome compiles this crate: an edit changes the DNA hash and
//! splits the ghost network. Nothing else belongs here.

use serde::{Deserialize, Serialize};

pub const SAMPLE_MS: u32 = 100;
/// x, y, z (i16, 1/`UNITS`), heading (u16, a full turn is 65536), flags (u8); big-endian.
pub const SAMPLE_BYTES: usize = 9;
pub const UNITS: f32 = 16.0;
pub const MIN_LAP_MS: u32 = 5_000;
pub const MAX_LAP_MS: u32 = 300_000;
/// Farthest a kart gets in one sample: over twice its top speed on a booster.
const MAX_STEP: f32 = 12.0;
/// No course is anywhere near this short.
const MIN_LENGTH: f32 = 300.0;
/// A first lap begins on the grid, behind the line it ends at.
const MAX_GAP: f32 = 150.0;
const MAX_ID_LEN: usize = 32;

const WEEK_MS: i64 = 7 * 24 * 3_600_000;
/// The Unix epoch was a Thursday; weeks begin on Monday, 00:00 UTC.
const EPOCH_OFFSET_MS: i64 = 3 * 24 * 3_600_000;
/// A race begun in one week may end, and be saved, in the next.
const WEEK_GRACE_MS: i64 = 3_600_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GhostLap {
    pub track_id: String,
    pub class: String,
    /// The game counts this up when its courses or karts change so much that older
    /// lines no longer compare. Each version has boards of its own.
    pub course_version: u16,
    pub character_id: String,
    pub lap_ms: u32,
    /// Driven in this week's challenge (`week_of`).
    pub week: Option<u32>,
    #[serde(with = "serde_bytes")]
    pub line: Vec<u8>,
}

/// The number of the week a moment (ms since the Unix epoch) lies in.
pub fn week_of(ms: i64) -> u32 {
    ((ms + EPOCH_OFFSET_MS).div_euclid(WEEK_MS)).clamp(0, u32::MAX as i64) as u32
}

/// Samples at 0, `SAMPLE_MS`, ... and one at the very end of the lap.
pub fn samples(lap_ms: u32) -> usize {
    lap_ms.div_ceil(SAMPLE_MS) as usize + 1
}

pub fn is_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= MAX_ID_LEN
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The text a board's address is made from. `week`: that week's challenge only.
pub fn board(track_id: &str, class: &str, course_version: u16, week: Option<u32>) -> String {
    match week {
        None => format!("laps.{course_version}.{track_id}.{class}"),
        Some(w) => format!("week.{w}.{course_version}.{track_id}.{class}"),
    }
}

impl GhostLap {
    pub fn board(&self, week: Option<u32>) -> String {
        board(&self.track_id, &self.class, self.course_version, week)
    }

    /// What a board says about a lap without its line being fetched.
    pub fn tag(&self) -> Vec<u8> {
        [&self.lap_ms.to_be_bytes(), self.character_id.as_bytes()].concat()
    }

    /// `at_ms`: when its driver saved it.
    pub fn validate(&self, at_ms: i64) -> Result<(), String> {
        for (name, id) in [("track_id", &self.track_id), ("class", &self.class), ("character_id", &self.character_id)] {
            if !is_id(id) {
                return Err(format!("{name} must be 1..={MAX_ID_LEN} characters of [A-Za-z0-9_-]"));
            }
        }
        if !(MIN_LAP_MS..=MAX_LAP_MS).contains(&self.lap_ms) {
            return Err(format!("lap_ms must be {MIN_LAP_MS}..={MAX_LAP_MS}"));
        }
        if self.week.is_some_and(|w| w != week_of(at_ms) && w != week_of(at_ms - WEEK_GRACE_MS)) {
            return Err("not driven in the week of its challenge".into());
        }
        if self.line.len() != samples(self.lap_ms) * SAMPLE_BYTES {
            return Err("the line is not as long as the lap".into());
        }
        let place = |s: &[u8]| [0, 2, 4].map(|i| i16::from_be_bytes([s[i], s[i + 1]]) as f32 / UNITS);
        let apart = |a: [f32; 3], b: [f32; 3]| (0..3).map(|i| (a[i] - b[i]) * (a[i] - b[i])).sum::<f32>().sqrt();
        let mut length = 0.0;
        let first = place(&self.line);
        let mut last = first;
        for s in self.line.chunks_exact(SAMPLE_BYTES).skip(1) {
            let here = place(s);
            let step = apart(last, here);
            if step > MAX_STEP {
                return Err("the line jumps farther than a kart can drive".into());
            }
            length += step;
            last = here;
        }
        if length < MIN_LENGTH {
            return Err("the line is too short for a lap".into());
        }
        if apart(first, last) > MAX_GAP {
            return Err("the line does not come back to where it began".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONDAY: i64 = 1_798_416_000_000; // 2026-12-28 00:00 UTC

    fn line(lap_ms: u32, radius: f32, turns: f32) -> Vec<u8> {
        let n = samples(lap_ms);
        (0..n)
            .flat_map(|i| {
                let a = i as f32 / (n - 1) as f32 * turns * std::f32::consts::TAU;
                let q = |v: f32| ((v * UNITS) as i16).to_be_bytes();
                [q(a.cos() * radius).as_slice(), &q(0.0), &q(a.sin() * radius), &[0, 0, 0]].concat()
            })
            .collect()
    }
    fn ghost() -> GhostLap {
        GhostLap {
            track_id: "palm-cove".into(),
            class: "100cc".into(),
            course_version: 1,
            character_id: "rex".into(),
            lap_ms: 30_050,
            week: None,
            line: line(30_050, 150.0, 1.0),
        }
    }

    #[test]
    fn a_drivable_lap_is_valid() {
        assert_eq!(ghost().validate(0), Ok(()));
        assert_eq!(samples(30_000), 301);
        assert_eq!(samples(30_050), 302);
    }

    #[test]
    fn weeks_begin_on_monday() {
        assert_eq!(week_of(MONDAY - 1) + 1, week_of(MONDAY));
        assert_eq!(week_of(MONDAY + WEEK_MS - 1), week_of(MONDAY));
        let w = GhostLap { week: Some(week_of(MONDAY)), ..ghost() };
        assert!(w.validate(MONDAY).is_ok());
        assert!(w.validate(MONDAY + WEEK_MS + WEEK_GRACE_MS - 1).is_ok());
        assert!(w.validate(MONDAY - 1).is_err());
        assert!(w.validate(MONDAY + WEEK_MS + WEEK_GRACE_MS).is_err());
    }

    #[test]
    fn impossible_laps_are_refused() {
        let bad: [(&str, fn(&mut GhostLap)); 9] = [
            ("track_id", |g| g.track_id = "a.b".into()),
            ("class", |g| g.class = String::new()),
            ("lap_ms", |g| g.lap_ms = 4_999),
            ("as long", |g| g.lap_ms -= 100),
            ("as long", |g| { g.line.pop(); }),
            ("jumps", |g| g.line[9 * 100] = 0x7f),
            ("jumps", |g| { g.lap_ms = 6_000; g.line = line(6_000, 150.0, 1.0) }),
            ("too short", |g| g.line = line(g.lap_ms, 20.0, 1.0)),
            ("come back", |g| g.line = line(g.lap_ms, 150.0, 0.5)),
        ];
        for (i, (why, f)) in bad.iter().enumerate() {
            let mut g = ghost();
            f(&mut g);
            let e = g.validate(0).expect_err(&format!("case {i}"));
            assert!(e.contains(why), "case {i}: {e}");
        }
    }
}
