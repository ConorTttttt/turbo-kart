//! Integrity zome of the `race_results` DNA: finishing orders signed by the
//! players who raced.
//!
//! Its own network beside `turbo_kart`, so adding it changes nothing for a
//! player who does not have it. A `RaceSheetEntry` has the same content for
//! everyone who agrees, hence one entry hash; each player's create action is
//! their signature under it. Only a player named on the sheet may sign it, and
//! a signature cannot be withdrawn. Lobbies live in the other DNA and are not
//! looked up here: that the sheet belongs to a real race is for its readers to
//! check against the host's locked race.

use hdi::prelude::*;
use holochain_moq_race_sheet::RaceSheet;

#[hdk_entry_helper]
#[derive(Clone, PartialEq)]
pub struct RaceSheetEntry {
    pub sheet: RaceSheet,
}

#[hdk_entry_types]
#[unit_enum(UnitEntryTypes)]
pub enum EntryTypes {
    RaceSheetEntry(RaceSheetEntry),
}

#[hdk_link_types]
pub enum LinkTypes {
    /// The race's lobby (an action hash of the `turbo_kart` DNA) -> `RaceSheetEntry` entry hash
    LobbyToSheet,
}

fn invalid(why: impl std::fmt::Display) -> ExternResult<ValidateCallbackResult> {
    Ok(ValidateCallbackResult::Invalid(why.to_string()))
}

/// `sheet` holds together and `author` raced in it.
fn check_sheet(author: &AgentPubKey, sheet: &RaceSheet) -> Result<(), String> {
    sheet.validate()?;
    match sheet.row(&author.to_string()) {
        Some(_) => Ok(()),
        None => Err(format!("{author} did not race and cannot sign this sheet")),
    }
}

#[hdk_extern]
pub fn genesis_self_check(_data: GenesisSelfCheckData) -> ExternResult<ValidateCallbackResult> {
    Ok(ValidateCallbackResult::Valid)
}

#[hdk_extern]
pub fn validate(op: Op) -> ExternResult<ValidateCallbackResult> {
    match op.flattened::<EntryTypes, LinkTypes>()? {
        FlatOp::CreateEntry(OpEntry::CreateEntry { app_entry, action }) => {
            let EntryTypes::RaceSheetEntry(e) = app_entry;
            match check_sheet(action.author(), &e.sheet) {
                Ok(()) => Ok(ValidateCallbackResult::Valid),
                Err(why) => invalid(why),
            }
        }
        FlatOp::CreateEntry(_) => Ok(ValidateCallbackResult::Valid),
        FlatOp::Link(OpLink::CreateLink { action, .. }) => {
            let Some(target) = action.target_address.clone().into_entry_hash() else {
                return invalid("link target must be an EntryHash");
            };
            let Ok(e) = RaceSheetEntry::try_from(must_get_entry(target)?.content) else {
                return invalid("link target is not a race sheet");
            };
            if let Err(why) = check_sheet(action.author(), &e.sheet) {
                return invalid(why);
            }
            let base = action.base_address.clone().into_action_hash();
            if base.is_some_and(|h| h.to_string() == e.sheet.lobby) && action.tag.0.is_empty() {
                Ok(ValidateCallbackResult::Valid)
            } else {
                invalid("a race sheet is linked from its own lobby only")
            }
        }
        FlatOp::Link(OpLink::DeleteLink { .. }) => invalid("links are append-only in this DNA"),
        FlatOp::Update(_) => invalid("a signed race sheet cannot be changed"),
        FlatOp::Delete(OpDelete { action }) => {
            // Revoking a capability deletes its grant, a system entry; main does
            // that when it retires the sidecar's key.
            let original = must_get_action(action.deletes_address.clone())?;
            if matches!(original.action().entry_type(), Some(EntryType::CapGrant)) {
                Ok(ValidateCallbackResult::Valid)
            } else {
                invalid("a signature cannot be withdrawn")
            }
        }
        FlatOp::CreateRecord(_) | FlatOp::AgentActivity(_) => Ok(ValidateCallbackResult::Valid),
    }
}
