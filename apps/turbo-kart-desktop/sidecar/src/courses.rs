//! Racing a course a player built, on the networks there already are.
//!
//! The `turbo_kart` rules know a fixed list of courses, so a lobby on a
//! player's course names a stand-in (`CARRIER`) there, and its host says in the
//! `player_courses` network which course it really is. Every such lobby needs an
//! invite code made from the course's id: an app that does not know player
//! courses, or has the wrong one, cannot join and so never races another course
//! than the rest.

use base64::Engine;
use holochain_moq_hdk_bridge::{call_zome, ZomeCaller};
use holochain_moq_kart_records::{LobbyCourse, LobbyHost, SetLobbyCourse};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::Mutex;

use crate::protocol::{IpcError, IpcErrorCode};

/// The built-in course with the shortest allowed lap (5 s), so its rules never
/// refuse a fair lap of a player's course.
pub const CARRIER: &str = "mirror-cove";

/// The `turbo_kart` invite code of a lobby on `course`. `secret` is the host's
/// own invite code, empty if anyone may join.
pub fn lobby_code(course: &str, secret: &str) -> String {
    let hash = Sha256::digest(format!("tkc1|{course}|{secret}"));
    format!("tkc1-{}", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(hash))
}

/// Which course each lobby races. A host's first choice stands, so what was
/// found once is never asked again.
#[derive(Default)]
pub struct LobbyCourses(Mutex<HashMap<String, LobbyCourse>>);

const MAX_KEPT: usize = 500;

impl LobbyCourses {
    pub fn known(&self, lobby: &str) -> Option<LobbyCourse> {
        self.0.lock().unwrap().get(lobby).cloned()
    }

    fn keep(&self, lobby: &str, course: &LobbyCourse) {
        let mut kept = self.0.lock().unwrap();
        if kept.len() >= MAX_KEPT {
            kept.clear();
        }
        kept.insert(lobby.to_string(), course.clone());
    }

    /// `None`: a lobby on a built-in course.
    pub async fn of(&self, zome: Option<&dyn ZomeCaller>, lobby: &str, host: &str, track_id: &str, invite_only: bool) -> Result<Option<LobbyCourse>, IpcError> {
        let Some(zome) = zome.filter(|_| track_id == CARRIER && invite_only) else {
            return Ok(None);
        };
        if let Some(c) = self.known(lobby) {
            return Ok(Some(c));
        }
        let input = LobbyHost { lobby: lobby.into(), host: host.into() };
        let found: Option<LobbyCourse> = call_zome(zome, "get_lobby_course", &input).await.map_err(failed)?;
        if let Some(c) = &found {
            self.keep(lobby, c);
        }
        Ok(found)
    }

    pub async fn set(&self, zome: &dyn ZomeCaller, lobby: &str, course: LobbyCourse) -> Result<(), IpcError> {
        let input = SetLobbyCourse { lobby: lobby.into(), course: course.course.clone(), open: course.open };
        call_zome::<_, ()>(zome, "set_lobby_course", &input).await.map_err(failed)?;
        self.keep(lobby, &course);
        Ok(())
    }

    /// Adds `course_id` and `course_open` to a lobby's state or listing when it
    /// races a player's course. A failed look leaves it as it is: such a lobby
    /// then shows as an invite-only one on the stand-in.
    pub async fn describe(&self, zome: Option<&dyn ZomeCaller>, lobby: &mut Value) {
        let text = |k: &str| lobby[k].as_str().unwrap_or_default().to_string();
        let (id, host, track) = (text("lobby_id"), text("host"), text("track_id"));
        match self.of(zome, &id, &host, &track, lobby["invite_only"] == true).await {
            Ok(Some(c)) => {
                lobby["course_id"] = c.course.into();
                lobby["course_open"] = c.open.into();
            }
            Ok(None) => {}
            Err(e) => eprintln!("kart-net-sidecar: which course lobby {id} races is unknown: {}", e.message),
        }
    }
}

pub fn failed(e: impl std::fmt::Display) -> IpcError {
    IpcError::new(IpcErrorCode::ControlPlane, e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_fits_the_game_and_depends_on_the_course_and_the_secret() {
        let code = lobby_code("uhCEkA", "");
        assert_eq!(code, lobby_code("uhCEkA", ""));
        assert!((6..=64).contains(&code.len()) && code.bytes().all(|b| (b'!'..=b'~').contains(&b)), "{code}");
        assert_ne!(code, lobby_code("uhCEkB", ""));
        assert_ne!(code, lobby_code("uhCEkA", "tiger-42"));
    }

    #[test]
    fn the_stand_in_allows_the_shortest_laps() {
        use holochain_moq_turbo_kart::TRACKS;
        let shortest = TRACKS.iter().map(|t| t.min_lap_ms).min();
        assert_eq!(TRACKS.iter().find(|t| t.id == CARRIER).map(|t| t.min_lap_ms), shortest);
    }
}
