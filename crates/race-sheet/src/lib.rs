//! A race's finishing order, as the players who raced sign it
//! (`race_results` DNA).
//!
//! Every player's app builds the same sheet from the host's final standings
//! and commits it. Equal content is one entry on the DHT, so the players who
//! signed it are the authors of its create actions.
//!
//! The integrity zome compiles this crate: an edit changes the DNA hash and
//! splits the results network. Nothing else belongs here.

use serde::{Deserialize, Serialize};

pub const MAX_GRID: usize = 8;
const MAX_ID_LEN: usize = 64;
const MAX_FINISH_MS: u32 = 100 * 600_000;

/// One player's row. Computer racers have none, so places may skip numbers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SheetRow {
    /// Place on the whole grid, computer racers included.
    pub place: u8,
    /// Agent key, base64.
    pub player: String,
    pub character_id: String,
    /// `None` = did not finish.
    pub finish_ms: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RaceSheet {
    /// The lobby's action hash in the `turbo_kart` DNA; it has one race.
    pub lobby: String,
    pub race_id: String,
    pub track_id: String,
    pub class: String,
    pub laps: u8,
    /// The players who started, by place.
    pub rows: Vec<SheetRow>,
}

/// A base64 Holochain hash of the kind `prefix` names (`uhCkk` action, `uhCAk` agent).
fn is_hash(s: &str, prefix: &str) -> bool {
    s.len() == 53
        && s.starts_with(prefix)
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn is_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= MAX_ID_LEN
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

impl RaceSheet {
    pub fn row(&self, player: &str) -> Option<&SheetRow> {
        self.rows.iter().find(|r| r.player == player)
    }

    /// Shape and consistency: at least two players, each once, in order of
    /// place, finishers first and never faster than someone ahead of them.
    pub fn validate(&self) -> Result<(), String> {
        if !is_hash(&self.lobby, "uhCkk") {
            return Err("lobby is not an action hash".into());
        }
        for (name, id) in [("race_id", &self.race_id), ("track_id", &self.track_id), ("class", &self.class)] {
            if !is_id(id) {
                return Err(format!("{name} must be 1..={MAX_ID_LEN} characters of [A-Za-z0-9_-]"));
            }
        }
        if !(1..=100).contains(&self.laps) {
            return Err("laps must be 1..=100".into());
        }
        if !(2..=MAX_GRID).contains(&self.rows.len()) {
            return Err(format!("a sheet has 2..={MAX_GRID} players"));
        }
        for (i, r) in self.rows.iter().enumerate() {
            if !is_hash(&r.player, "uhCAk") || !is_id(&r.character_id) {
                return Err("a row names no valid player or character".into());
            }
            if !(1..=MAX_GRID as u8).contains(&r.place) {
                return Err(format!("place must be 1..={MAX_GRID}"));
            }
            if r.finish_ms.is_some_and(|ms| !(1..=MAX_FINISH_MS).contains(&ms)) {
                return Err("impossible finish time".into());
            }
            if self.rows[..i].iter().any(|o| o.player == r.player) {
                return Err("a player appears twice".into());
            }
            let Some(ahead) = i.checked_sub(1).map(|i| &self.rows[i]) else {
                continue;
            };
            if ahead.place >= r.place {
                return Err("rows must be in order of place".into());
            }
            match (ahead.finish_ms, r.finish_ms) {
                (None, Some(_)) => return Err("a finisher is behind a player who did not finish".into()),
                (Some(a), Some(b)) if b < a => return Err("a faster finisher is behind a slower one".into()),
                _ => {}
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player(c: char) -> String {
        format!("uhCAk{}", c.to_string().repeat(48))
    }
    fn sheet() -> RaceSheet {
        let row = |place, c, finish_ms| SheetRow { place, player: player(c), character_id: "rex".into(), finish_ms };
        RaceSheet {
            lobby: format!("uhCkk{}", "a".repeat(48)),
            race_id: "race-1".into(),
            track_id: "palm-cove".into(),
            class: "100cc".into(),
            laps: 3,
            rows: vec![row(1, 'a', Some(90_000)), row(3, 'b', Some(90_000)), row(8, 'c', None)],
        }
    }

    #[test]
    fn a_consistent_sheet_is_valid() {
        assert_eq!(sheet().validate(), Ok(()));
    }

    #[test]
    fn inconsistent_sheets_are_refused() {
        let bad: [fn(&mut RaceSheet); 11] = [
            |s| s.lobby = player('a'),
            |s| s.race_id = "a/b".into(),
            |s| s.laps = 0,
            |s| s.rows.truncate(1),
            |s| s.rows[1].place = 1,
            |s| s.rows[2].place = 9,
            |s| s.rows[1].player = player('a'),
            |s| s.rows[1].player = "bob".into(),
            |s| s.rows[1].finish_ms = Some(89_999),
            |s| s.rows[0].finish_ms = None,
            |s| s.rows[0].finish_ms = Some(0),
        ];
        for (i, f) in bad.iter().enumerate() {
            let mut s = sheet();
            f(&mut s);
            assert!(s.validate().is_err(), "case {i}");
        }
    }
}
