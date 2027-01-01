//! Integrity zome of the `ghost_laps` DNA: laps with the line they were driven on.
//!
//! Its own network beside `turbo_kart`, so adding it changes nothing for a
//! player who does not have it. Every computer that stores a ghost first checks
//! that its line could have been driven in its time (`GhostLap::validate`).
//! Each board links to its ghosts; a driver who gets faster takes their own
//! older link away, so a board stays one short list.

use hdi::prelude::*;
use holochain_moq_ghost_lap::GhostLap;

#[hdk_entry_helper]
#[derive(Clone, PartialEq)]
pub struct GhostEntry {
    pub ghost: GhostLap,
}

#[hdk_entry_types]
#[unit_enum(UnitEntryTypes)]
pub enum EntryTypes {
    GhostEntry(GhostEntry),
}

#[hdk_link_types]
pub enum LinkTypes {
    /// path(`GhostLap::board(None)`) -> `GhostEntry` action; tag = `GhostLap::tag()`
    Board,
    /// The same for the week's challenge: path(`GhostLap::board(week)`)
    WeekBoard,
}

fn invalid(why: impl std::fmt::Display) -> ExternResult<ValidateCallbackResult> {
    Ok(ValidateCallbackResult::Invalid(why.to_string()))
}

#[hdk_extern]
pub fn genesis_self_check(_data: GenesisSelfCheckData) -> ExternResult<ValidateCallbackResult> {
    Ok(ValidateCallbackResult::Valid)
}

fn validate_link(link_type: LinkTypes, action: &TypedAction<CreateLinkData>) -> ExternResult<ValidateCallbackResult> {
    let Some(target) = action.target_address.clone().into_action_hash() else {
        return invalid("link target must be an ActionHash");
    };
    let record = must_get_valid_record(target)?;
    if record.action().author() != action.author() {
        return invalid("a driver links their own ghosts only");
    }
    let Ok(Some(GhostEntry { ghost })) = record.entry().to_app_option::<GhostEntry>() else {
        return invalid("link target is not a ghost");
    };
    let board = match (link_type, ghost.week) {
        (LinkTypes::Board, _) => ghost.board(None),
        (LinkTypes::WeekBoard, Some(_)) => ghost.board(ghost.week),
        (LinkTypes::WeekBoard, None) => return invalid("this lap was not driven in a weekly challenge"),
    };
    if action.base_address == Path::from(board).path_entry_hash()?.into() && action.tag.0 == ghost.tag() {
        Ok(ValidateCallbackResult::Valid)
    } else {
        invalid("a ghost is linked from its own board, with its own time")
    }
}

#[hdk_extern]
pub fn validate(op: Op) -> ExternResult<ValidateCallbackResult> {
    match op.flattened::<EntryTypes, LinkTypes>()? {
        FlatOp::CreateEntry(OpEntry::CreateEntry { app_entry, action }) => {
            let EntryTypes::GhostEntry(e) = app_entry;
            match e.ghost.validate(action.timestamp().as_millis()) {
                Ok(()) => Ok(ValidateCallbackResult::Valid),
                Err(why) => invalid(why),
            }
        }
        FlatOp::CreateEntry(_) => Ok(ValidateCallbackResult::Valid),
        FlatOp::Link(OpLink::CreateLink { link_type, action }) => validate_link(link_type, &action),
        FlatOp::Link(OpLink::DeleteLink { action, .. }) => {
            let link = must_get_action(action.link_add_address.clone())?;
            if link.action().author() == action.author() {
                Ok(ValidateCallbackResult::Valid)
            } else {
                invalid("a driver removes their own ghosts only")
            }
        }
        FlatOp::Update(_) => invalid("a ghost cannot be changed"),
        FlatOp::Delete(OpDelete { action }) => {
            // Revoking a capability deletes its grant, a system entry; main does
            // that when it retires the sidecar's key.
            let original = must_get_action(action.deletes_address.clone())?;
            if matches!(original.action().entry_type(), Some(EntryType::CapGrant)) {
                Ok(ValidateCallbackResult::Valid)
            } else {
                invalid("a ghost cannot be deleted")
            }
        }
        FlatOp::CreateRecord(_) | FlatOp::AgentActivity(_) => Ok(ValidateCallbackResult::Valid),
    }
}
