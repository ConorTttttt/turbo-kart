//! Coordinator zome of the `ghost_laps` DNA: save a lap with its line, list
//! each driver's fastest, and fetch one to race against.

use ghost_laps_integrity::{EntryTypes, GhostEntry, LinkTypes};
use hdk::prelude::*;
use holochain_moq_ghost_lap::{board, GhostLap};
use holochain_moq_kart_records::{GhostBoardInput, GhostRow, GhostSaved, MAX_GHOST_BOARD};
use std::collections::HashSet;

fn guest(msg: impl std::fmt::Display) -> WasmError {
    wasm_error!(WasmErrorInner::Guest(msg.to_string()))
}

fn address(board: String) -> ExternResult<AnyLinkableHash> {
    Ok(Path::from(board).path_entry_hash()?.into())
}

/// A link's row. Validation binds the tag and the author to the ghost's.
fn row(link: &Link) -> Option<GhostRow> {
    let (ms, character) = link.tag.0.split_first_chunk::<4>()?;
    Some(GhostRow {
        ghost_id: link.target.clone().into_action_hash()?.to_string(),
        player: link.author.to_string(),
        character_id: String::from_utf8(character.to_vec()).ok()?,
        lap_ms: u32::from_be_bytes(*ms),
        at_ms: link.timestamp.as_millis(),
    })
}

/// Save a lap if it beats this player's own on its board, or on its week's.
#[hdk_extern]
pub fn save_ghost(ghost: GhostLap) -> ExternResult<GhostSaved> {
    ghost.validate(sys_time()?.as_millis()).map_err(guest)?;
    let me = agent_info()?.agent_initial_pubkey;
    let mut boards = vec![(LinkTypes::Board, ghost.board(None))];
    if ghost.week.is_some() {
        boards.push((LinkTypes::WeekBoard, ghost.board(ghost.week)));
    }
    let mut beaten = Vec::new();
    let mut best: Option<GhostRow> = None;
    for (kind, name) in boards {
        let base = address(name)?;
        // This player wrote these links, so they are on this computer.
        let mine = get_links(LinkQuery::try_new(base.clone(), kind)?.author(me.clone()), GetStrategy::Local)?;
        let fastest = mine.iter().filter_map(row).min_by_key(|r| r.lap_ms);
        if fastest.as_ref().map_or(true, |r| ghost.lap_ms < r.lap_ms) {
            beaten.push((kind, base, mine));
        } else if best.is_none() {
            best = fastest;
        }
    }
    if beaten.is_empty() {
        let r = best.ok_or_else(|| guest("no board"))?;
        return Ok(GhostSaved { saved: false, ghost_id: r.ghost_id, lap_ms: r.lap_ms });
    }
    let (lap_ms, tag) = (ghost.lap_ms, ghost.tag());
    let id = create_entry(EntryTypes::GhostEntry(GhostEntry { ghost }))?;
    for (kind, base, old) in beaten {
        create_link(base, id.clone(), kind, LinkTag(tag.clone()))?;
        for link in old {
            delete_link(link.create_link_hash, GetOptions::local())?;
        }
    }
    Ok(GhostSaved { saved: true, ghost_id: id.to_string(), lap_ms })
}

/// Each driver's fastest ghost on a board, fastest first. Reads links only.
#[hdk_extern]
pub fn get_ghost_board(input: GhostBoardInput) -> ExternResult<Vec<GhostRow>> {
    let base = address(board(&input.track_id, &input.class, input.course_version, input.week))?;
    let kind = if input.week.is_some() { LinkTypes::WeekBoard } else { LinkTypes::Board };
    let links = get_links(LinkQuery::try_new(base, kind)?, GetStrategy::default())?;
    let mut rows: Vec<GhostRow> = links.iter().filter_map(row).collect();
    rows.sort_by(|a, b| (a.lap_ms, a.at_ms, &a.player).cmp(&(b.lap_ms, b.at_ms, &b.player)));
    let mut seen = HashSet::new();
    rows.retain(|r| seen.insert(r.player.clone()));
    rows.truncate(input.limit.min(MAX_GHOST_BOARD) as usize);
    Ok(rows)
}

/// One ghost with its line, or `None` if nobody reachable has it.
#[hdk_extern]
pub fn get_ghost(id: String) -> ExternResult<Option<GhostLap>> {
    // holo_hash's parser panics on some malformed text.
    let looks_right = id.len() == 53
        && id.starts_with("uhCkk")
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    let hash = looks_right
        .then(|| ActionHash::try_from(id.as_str()).ok())
        .flatten()
        .ok_or_else(|| guest(format!("{id:?} is not a ghost id")))?;
    let Some(record) = get(hash, GetOptions::default())? else {
        return Ok(None);
    };
    Ok(record.entry().to_app_option::<GhostEntry>().map_err(guest)?.map(|e| e.ghost))
}
