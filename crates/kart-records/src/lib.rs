//! What players read back from saved race results (`RaceResult` entries of the
//! `turbo_kart` DNA). The entries and their validation are unchanged since
//! 0.5.0; these are only the shapes of the coordinator's answers.
//!
//! Never move these into `crates/turbo-kart`: the integrity zome compiles that
//! crate, so an edit there can change the DNA hash and split the network.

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
