//! Integrity zome of the `player_courses` DNA: courses built by players, and
//! which course a lobby races.
//!
//! Its own network beside `turbo_kart`, so adding it changes nothing for a
//! player who does not have it. A course cannot be changed once published: an
//! edited course is another course. Lobbies live in the other DNA and are not
//! looked up here; readers use only the lobby host's own link.

use hdi::prelude::*;
use holochain_moq_player_course::Course;

/// path(this) -> every published course
pub const ALL_COURSES: &str = "courses";
/// Room for a short note on a link, which the coordinator reads.
const MAX_TAG_BYTES: usize = 64;

#[hdk_entry_helper]
#[derive(Clone, PartialEq)]
pub struct CourseEntry {
    pub course: Course,
}

#[hdk_entry_types]
#[unit_enum(UnitEntryTypes)]
pub enum EntryTypes {
    CourseEntry(CourseEntry),
}

#[hdk_link_types]
pub enum LinkTypes {
    /// path(`ALL_COURSES`) -> `CourseEntry` entry hash
    AllCourses,
    /// A lobby (an action hash of the `turbo_kart` DNA) -> `CourseEntry` entry hash
    LobbyToCourse,
}

fn invalid(why: impl std::fmt::Display) -> ExternResult<ValidateCallbackResult> {
    Ok(ValidateCallbackResult::Invalid(why.to_string()))
}

#[hdk_extern]
pub fn genesis_self_check(_data: GenesisSelfCheckData) -> ExternResult<ValidateCallbackResult> {
    Ok(ValidateCallbackResult::Valid)
}

#[hdk_extern]
pub fn validate(op: Op) -> ExternResult<ValidateCallbackResult> {
    match op.flattened::<EntryTypes, LinkTypes>()? {
        FlatOp::CreateEntry(OpEntry::CreateEntry { app_entry, .. }) => {
            let EntryTypes::CourseEntry(e) = app_entry;
            match e.course.validate() {
                Ok(()) => Ok(ValidateCallbackResult::Valid),
                Err(why) => invalid(why),
            }
        }
        FlatOp::CreateEntry(_) => Ok(ValidateCallbackResult::Valid),
        FlatOp::Link(OpLink::CreateLink { link_type, action }) => {
            let Some(target) = action.target_address.clone().into_entry_hash() else {
                return invalid("link target must be an EntryHash");
            };
            if CourseEntry::try_from(must_get_entry(target)?.content).is_err() {
                return invalid("link target is not a course");
            }
            let base = action.base_address.clone();
            let right_base = match link_type {
                LinkTypes::AllCourses => base == Path::from(ALL_COURSES).path_entry_hash()?.into(),
                LinkTypes::LobbyToCourse => base.into_action_hash().is_some(),
            };
            if right_base && action.tag.0.len() <= MAX_TAG_BYTES {
                Ok(ValidateCallbackResult::Valid)
            } else {
                invalid("a course is linked from the course list or from a lobby")
            }
        }
        FlatOp::Link(OpLink::DeleteLink { action, .. }) => {
            let link = must_get_action(action.link_add_address.clone())?;
            if link.action().author() == action.author() {
                Ok(ValidateCallbackResult::Valid)
            } else {
                invalid("a player removes their own links only")
            }
        }
        FlatOp::Update(_) => invalid("a published course cannot be changed"),
        FlatOp::Delete(OpDelete { action }) => {
            // Revoking a capability deletes its grant, a system entry; main does
            // that when it retires the sidecar's key.
            let original = must_get_action(action.deletes_address.clone())?;
            if matches!(original.action().entry_type(), Some(EntryType::CapGrant)) {
                Ok(ValidateCallbackResult::Valid)
            } else {
                invalid("a course cannot be deleted; its author can unlist it")
            }
        }
        FlatOp::CreateRecord(_) | FlatOp::AgentActivity(_) => Ok(ValidateCallbackResult::Valid),
    }
}
