//! What players read back from saved race results (`RaceResult` entries of the
//! `turbo_kart` DNA). The entries and their validation are unchanged since
//! 0.5.0; these are only the shapes of the coordinator's answers.
//!
//! Never move these into `crates/turbo-kart`: the integrity zome compiles that
//! crate, so an edit there can change the DNA hash and split the network.

use holochain_moq_race_sheet::RaceSheet;
use serde::{Deserialize, Serialize};

/// Most rows one lap board returns.
pub const MAX_LAP_BOARD: u32 = 50;
/// Most results one lap board request examines.
pub const MAX_LAP_SCAN: usize = 200;

/// `get_lap_board`: the fastest lap of each driver on one course.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LapBoardInput {
    pub track_id: String,
    /// Speed class ("50cc", "100cc", "150cc"): their lap times do not compare.
    pub class: String,
    pub limit: u32,
}

/// One driver's fastest lap.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LapRecord {
    /// The driver's agent key (base64): the signed author of the result.
    pub player: String,
    pub character_id: String,
    pub lap_ms: u32,
    /// The result's `ActionHash` (base64).
    pub result_id: String,
    /// When the driver saved it (ms since the Unix epoch).
    pub at_ms: i64,
}

/// `get_result_checks`: who has confirmed a result this computer saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResultChecks {
    /// Other players' computers that validated it and signed a receipt.
    pub validators: u32,
}

/// Most results one `get_driver_results` returns.
pub const MAX_DRIVER_RESULTS: u32 = 50;

/// `get_driver_results`: one driver's latest saved results.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriverResultsInput {
    /// The driver's agent key (base64).
    pub player: String,
    pub limit: u32,
}

/// One saved result with the race it belongs to. Time and place are the
/// driver's own report; course, class, laps and roster are the host's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriverResult {
    pub result_id: String,
    pub race_id: String,
    /// The race's lobby, which its signed sheets hang off (`RaceSignatures`).
    pub lobby: String,
    pub at_ms: i64,
    pub track_id: String,
    pub class: String,
    pub laps: u8,
    pub character_id: String,
    /// Place on the whole grid, computer racers included.
    pub place: u8,
    /// `None` = did not finish.
    pub finish_ms: Option<u32>,
    pub best_lap_ms: Option<u32>,
    /// The other players in the race (agent keys, base64).
    pub rivals: Vec<String>,
}

/// Most races one `get_race_signatures` may ask about, and most sheets it
/// returns for each: together they fit the desktop app's 64 KiB messages.
pub const MAX_SIGNATURE_RACES: usize = 10;
pub const MAX_SIGNED_SHEETS: usize = 3;

/// A finishing order and the players who signed it, in the order they did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedSheet {
    pub sheet: RaceSheet,
    pub signed_by: Vec<String>,
}

/// What the players of one race signed. More than one sheet: they disagree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RaceSignatures {
    pub lobby: String,
    pub sheets: Vec<SignedSheet>,
}

/// Most rows one `get_ghost_board` returns.
pub const MAX_GHOST_BOARD: u32 = 50;

/// `get_ghost_board`: each driver's fastest ghost on one course.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GhostBoardInput {
    pub track_id: String,
    pub class: String,
    pub course_version: u16,
    /// Only laps of this week's challenge.
    pub week: Option<u32>,
    pub limit: u32,
}

/// One driver's fastest ghost; its line is fetched apart (`get_ghost`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GhostRow {
    /// The ghost's `ActionHash` (base64).
    pub ghost_id: String,
    /// The driver's agent key (base64), who signed it.
    pub player: String,
    pub character_id: String,
    pub lap_ms: u32,
    pub at_ms: i64,
}

/// `save_ghost`: this player's fastest ghost on the board, after the save.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GhostSaved {
    /// False: an earlier lap was as fast, and nothing was written.
    pub saved: bool,
    pub ghost_id: String,
    pub lap_ms: u32,
}

/// Most courses one `list_courses` returns.
pub const MAX_COURSES_LISTED: u32 = 50;

/// `list_courses`: published courses, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CourseListInput {
    pub skip: u32,
    pub limit: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CourseRow {
    /// The course's entry hash: the fingerprint of its content.
    pub id: String,
    /// Who listed it first (agent key, base64).
    pub author: String,
    pub at_ms: i64,
    /// `None`: the course itself has not arrived here yet.
    pub format: Option<u16>,
    pub name: Option<String>,
}

/// `set_lobby_course`: the course a lobby of the `turbo_kart` DNA races.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetLobbyCourse {
    pub lobby: String,
    pub course: String,
    pub open: bool,
}

/// `get_lobby_course`. The host is who the `turbo_kart` DNA says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LobbyHost {
    pub lobby: String,
    pub host: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LobbyCourse {
    pub course: String,
    /// Anyone may join; otherwise the host gave it an invite code.
    pub open: bool,
}
