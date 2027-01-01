//! This player's result of a race that ended, for saving on Holochain.
//!
//! Finish time, place, character, race and lobby come from the locked
//! admission and the last authoritative progress this sidecar accepted
//! (`progress.rs` checks), never from the renderer. The renderer supplies the
//! best lap only, and it must fit that progress. This is still the players'
//! own report, not proof of honest driving.

use holochain_moq_race_sheet::{RaceSheet, SheetRow};
use holochain_moq_turbo_kart::RaceResult;

use crate::progress::{race_status, racer_state, Body, Racer};
use crate::protocol::{IpcError, IpcErrorCode};
use crate::realtime::Session;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ended {
    pub lobby: String,
    pub race_id: String,
    pub player: String,
    pub character_id: String,
    pub racer: Racer,
    pub min_lap_ms: u32,
    /// The host resolved every racer, so nothing is being raced any more.
    pub completed: bool,
    /// The finishing order to sign: only once completed, and with a rival to agree with.
    pub sheet: Option<RaceSheet>,
}

fn not_ready(why: &str) -> IpcError {
    IpcError::new(IpcErrorCode::RaceNotReady, why)
}

impl Ended {
    /// This player's outcome so far, if it can no longer change.
    pub fn of(s: &Session) -> Result<Self, IpcError> {
        let a = &s.admission;
        let (progress, absent) = s.race.as_ref().map(|r| {
            let c = r.ctl.lock().unwrap();
            (c.progress.clone(), c.schedule.as_ref().map(|s| s.absent.clone()).unwrap_or_default())
        }).unwrap_or_default();
        let body = progress.ok_or_else(|| not_ready("no progress for this race"))?;
        let index = a.members.iter().position(|m| m.agent == a.local).ok_or_else(|| not_ready("not in this race"))?;
        let mut ended = Self::from_progress(&body, index, a.lobby.clone(), a.race_id.as_str().into(), a.local.clone(),
            a.members[index].character_id.clone(), a.config.min_lap_ms())?;
        if ended.completed {
            let players: Vec<(String, String)> = a.members.iter().map(|m| (m.agent.clone(), m.character_id.clone())).collect();
            ended.sheet = sheet(&body, &players, &absent, RaceSheet {
                lobby: a.lobby.clone(), race_id: a.race_id.as_str().into(), track_id: a.config.track_id.clone(),
                class: a.config.class.clone(), laps: a.config.laps, rows: Vec::new(),
            });
        }
        Ok(ended)
    }

    fn from_progress(body: &Body, index: usize, lobby: String, race_id: String, player: String, character_id: String, min_lap_ms: u32) -> Result<Self, IpcError> {
        let racer = *body.racers.get(index).ok_or_else(|| not_ready("not on this grid"))?;
        let completed = body.status == race_status::COMPLETED;
        if racer.state != racer_state::FINISHED && !completed {
            return Err(not_ready("the race is still running"));
        }
        Ok(Self { lobby, race_id, player, character_id, racer, min_lap_ms, completed, sheet: None })
    }

    /// The entry to publish. The best lap must be at least the course's
    /// minimum and no slower than the average of the laps it is the best of.
    pub fn result(&self, best_lap_ms: Option<u32>) -> Result<RaceResult, IpcError> {
        let laps = u32::from(self.racer.laps);
        if let Some(best) = best_lap_ms {
            if laps == 0 || best < self.min_lap_ms || best > self.racer.lap_ms.div_ceil(laps) {
                return Err(IpcError::new(IpcErrorCode::InvalidInput, format!("a best lap of {best} ms does not fit this race")));
            }
        }
        Ok(RaceResult {
            race_id: self.race_id.clone(),
            lobby: self.lobby.clone(),
            player: self.player.clone(),
            character_id: self.character_id.clone(),
            finish_ms: (self.racer.finish_ms != 0).then_some(self.racer.finish_ms),
            best_lap_ms,
            place: self.racer.place,
        })
    }
}

/// The sheet of a completed race. Everyone builds it from the host's final
/// standings, so everyone who agrees gets the same bytes: only what those
/// standings, the locked admission and the schedule say may go in. `players`
/// are (agent, character) in grid order.
fn sheet(body: &Body, players: &[(String, String)], absent: &[String], mut sheet: RaceSheet) -> Option<RaceSheet> {
    for (i, (agent, character)) in players.iter().enumerate() {
        let racer = body.racers.get(i)?;
        if absent.contains(agent) { continue; }
        sheet.rows.push(SheetRow { place: racer.place, player: agent.clone(), character_id: character.clone(), finish_ms: (racer.finish_ms != 0).then_some(racer.finish_ms) });
    }
    sheet.rows.sort_by_key(|r| r.place);
    sheet.validate().is_ok().then_some(sheet)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ended(status: u8, state: u8, laps: u8, lap_ms: u32, finish_ms: u32) -> Result<Ended, IpcError> {
        let mut racers: Vec<Racer> = (0..8u8).map(|i| Racer { index: i, place: i + 1, ..Default::default() }).collect();
        racers[1] = Racer { index: 1, place: 1, state, laps, lap_ms, finish_ms, ..Default::default() };
        let body = Body { status, laps: 3, seq: 1, race_ms: 100_000, racers };
        Ended::from_progress(&body, 1, "lobby".into(), "race".into(), "me".into(), "rex".into(), 20_000)
    }

    #[test]
    fn a_finisher_gets_the_hosts_time_and_place() {
        let e = ended(race_status::FINISHING, racer_state::FINISHED, 3, 90_000, 90_000).unwrap();
        assert!(!e.completed);
        let r = e.result(Some(29_000)).unwrap();
        assert_eq!((r.finish_ms, r.best_lap_ms, r.place), (Some(90_000), Some(29_000), 1));
        assert!(ended(race_status::COMPLETED, racer_state::FINISHED, 3, 90_000, 90_000).unwrap().completed);
    }

    #[test]
    fn an_unfinished_race_is_saved_only_once_the_host_completed_it() {
        assert_eq!(ended(race_status::RUNNING, racer_state::RACING, 1, 30_000, 0).unwrap_err().code, IpcErrorCode::RaceNotReady);
        let r = ended(race_status::COMPLETED, racer_state::DNF, 1, 30_000, 0).unwrap().result(Some(30_000)).unwrap();
        assert_eq!((r.finish_ms, r.best_lap_ms), (None, Some(30_000)));
    }

    #[test]
    fn a_best_lap_must_fit_the_race() {
        let e = ended(race_status::COMPLETED, racer_state::FINISHED, 3, 90_000, 90_000).unwrap();
        for bad in [0, 19_999, 30_001, u32::MAX] { assert!(e.result(Some(bad)).is_err(), "{bad}"); }
        for ok in [20_000, 30_000] { assert!(e.result(Some(ok)).is_ok(), "{ok}"); }
        assert!(e.result(None).is_ok());
        assert!(ended(race_status::COMPLETED, racer_state::DNF, 0, 0, 0).unwrap().result(Some(30_000)).is_err());
    }

    #[test]
    fn the_sheet_lists_the_players_who_started_by_place() {
        let id = |kind: &str, c: &str| format!("uh{kind}{}", c.repeat(48));
        let mut racers: Vec<Racer> = (0..8u8).map(|i| Racer { index: i, place: i + 1, state: racer_state::DNF, ..Default::default() }).collect();
        for (i, place, finish_ms) in [(0, 2, 91_000), (1, 8, 0), (2, 1, 90_000), (7, 3, 0)] { racers[i].place = place; racers[i].finish_ms = finish_ms; }
        let body = Body { status: race_status::COMPLETED, laps: 3, seq: 9, race_ms: 100_000, racers };
        let players: Vec<(String, String)> = ["a", "b", "c"].iter().map(|c| (id("CAk", c), "rex".into())).collect();
        let empty = RaceSheet { lobby: id("Ckk", "x"), race_id: "race".into(), track_id: "palm-cove".into(), class: "100cc".into(), laps: 3, rows: vec![] };
        let s = sheet(&body, &players, &[players[1].0.clone()], empty.clone()).unwrap();
        assert_eq!(s.rows.iter().map(|r| (r.place, r.player.clone(), r.finish_ms)).collect::<Vec<_>>(),
            vec![(1, players[2].0.clone(), Some(90_000)), (2, players[0].0.clone(), Some(91_000))]);
        // Nobody to agree with: nothing to sign.
        assert_eq!(sheet(&body, &players[..1], &[], empty), None);
    }
}
