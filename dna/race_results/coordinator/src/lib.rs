//! Coordinator zome of the `race_results` DNA: sign a race's finishing order,
//! and read who signed what.

use hdk::prelude::*;
use holochain_moq_kart_records::{RaceSignatures, SignedSheet, MAX_SIGNATURE_RACES, MAX_SIGNED_SHEETS};
use holochain_moq_race_sheet::{RaceSheet, MAX_GRID};
use race_results_integrity::{EntryTypes, LinkTypes, RaceSheetEntry, UnitEntryTypes};

fn guest(msg: impl std::fmt::Display) -> WasmError {
    wasm_error!(WasmErrorInner::Guest(msg.to_string()))
}

fn lobby_hash(id: &str) -> ExternResult<ActionHash> {
    // holo_hash's parser panics on some malformed text.
    let looks_right = id.len() == 53
        && id.starts_with("uhCkk")
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    looks_right
        .then(|| ActionHash::try_from(id).ok())
        .flatten()
        .ok_or_else(|| guest(format!("{id:?} is not a lobby id")))
}

/// Sign this race's finishing order. A player signs one sheet per race: asked
/// again, this returns the sheet already signed, whatever the new one says.
#[hdk_extern]
pub fn sign_race_sheet(sheet: RaceSheet) -> ExternResult<EntryHash> {
    sheet.validate().map_err(guest)?;
    let base = lobby_hash(&sheet.lobby)?;
    let filter = ChainQueryFilter::new()
        .entry_type(UnitEntryTypes::RaceSheetEntry.try_into()?)
        .include_entries(true);
    for record in query(filter)? {
        let entry: Option<RaceSheetEntry> = record.entry().to_app_option().map_err(guest)?;
        if let (Some(e), Some(hash)) = (entry, record.action().entry_hash()) {
            if e.sheet.lobby == sheet.lobby {
                return Ok(hash.clone());
            }
        }
    }
    let entry = RaceSheetEntry { sheet };
    let hash = hash_entry(&entry)?;
    create_entry(EntryTypes::RaceSheetEntry(entry))?;
    create_link(base, hash.clone(), LinkTypes::LobbyToSheet, ())?;
    Ok(hash)
}

/// The sheets signed for each of these races (lobby ids), the one with the most
/// signatures first. A player who signed two sheets counts for the first only.
#[hdk_extern]
pub fn get_race_signatures(lobbies: Vec<String>) -> ExternResult<Vec<RaceSignatures>> {
    if lobbies.len() > MAX_SIGNATURE_RACES {
        return Err(guest(format!("at most {MAX_SIGNATURE_RACES} races per request")));
    }
    lobbies.into_iter().map(race_signatures).collect()
}

fn race_signatures(lobby: String) -> ExternResult<RaceSignatures> {
    let mut targets: Vec<EntryHash> = Vec::new();
    for link in get_links(
        LinkQuery::try_new(lobby_hash(&lobby)?, LinkTypes::LobbyToSheet)?,
        GetStrategy::default(),
    )? {
        if let Some(h) = link.target.into_entry_hash() {
            if !targets.contains(&h) && targets.len() < MAX_GRID {
                targets.push(h);
            }
        }
    }
    // (when, who, which sheet), to find each player's first signature.
    let mut signed: Vec<(Timestamp, String, usize)> = Vec::new();
    let mut sheets: Vec<SignedSheet> = Vec::new();
    for target in targets {
        let Some(Details::Entry(details)) = get_details(target, GetOptions::default())? else {
            continue;
        };
        let Ok(e) = RaceSheetEntry::try_from(details.entry) else {
            continue;
        };
        if e.sheet.lobby != lobby || e.sheet.validate().is_err() {
            continue;
        }
        for action in details.actions {
            let who = action.action().author().to_string();
            if e.sheet.row(&who).is_some() {
                signed.push((action.action().timestamp(), who, sheets.len()));
            }
        }
        sheets.push(SignedSheet { sheet: e.sheet, signed_by: Vec::new() });
    }
    signed.sort();
    for (_, who, i) in signed {
        if !sheets.iter().any(|s| s.signed_by.contains(&who)) {
            sheets[i].signed_by.push(who);
        }
    }
    sheets.retain(|s| !s.signed_by.is_empty());
    sheets.sort_by_key(|s| std::cmp::Reverse(s.signed_by.len()));
    sheets.truncate(MAX_SIGNED_SHEETS);
    Ok(RaceSignatures { lobby, sheets })
}
