//! A course a player built (`player_courses` DNA).
//!
//! The network's rules hold only this envelope. What is inside `data` belongs to
//! the game, which reads it by `format` and checks it (src/course-check.js in the
//! game) before building, publishing or racing it. So a new kind of ramp or theme
//! needs a game update, never a new network.
//!
//! The integrity zome compiles this crate: an edit changes the DNA hash and
//! splits the courses network. Nothing else belongs here.

use serde::{Deserialize, Serialize};

pub const MAX_NAME_CHARS: usize = 32;
pub const MAX_NAME_BYTES: usize = 128;
/// A course of 64 points with features is about 3 KB.
pub const MAX_DATA_BYTES: usize = 16 * 1024;

/// Equal content is one entry, so its entry hash is the course's fingerprint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Course {
    /// Which reader `data` needs. A game that does not know it does not offer the course.
    pub format: u16,
    pub name: String,
    /// The course as JSON text.
    pub data: String,
}

impl Course {
    pub fn validate(&self) -> Result<(), String> {
        if self.format == 0 {
            return Err("format 0 is reserved".into());
        }
        let hidden = |c: char| {
            c.is_control() || matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
        };
        if !(1..=MAX_NAME_CHARS).contains(&self.name.chars().count())
            || self.name.len() > MAX_NAME_BYTES
            || self.name.trim() != self.name
            || self.name.chars().any(hidden)
        {
            return Err(format!("a course name is 1-{MAX_NAME_CHARS} visible characters"));
        }
        if !(2..=MAX_DATA_BYTES).contains(&self.data.len()) {
            return Err(format!("a course is at most {MAX_DATA_BYTES} bytes"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_envelope_is_checked() {
        let ok = Course { format: 1, name: "Loop".into(), data: "{}".into() };
        ok.validate().unwrap();
        Course { format: 900, data: "{\"from\":\"the future\"}".into(), ..ok.clone() }.validate().unwrap();
        for bad in [
            Course { format: 0, ..ok.clone() },
            Course { name: "".into(), ..ok.clone() },
            Course { name: " Loop".into(), ..ok.clone() },
            Course { name: "a\u{202E}b".into(), ..ok.clone() },
            Course { name: "x".repeat(33), ..ok.clone() },
            Course { data: "x".repeat(MAX_DATA_BYTES + 1), ..ok.clone() },
        ] {
            assert!(bad.validate().is_err(), "{bad:?}");
        }
    }
}
