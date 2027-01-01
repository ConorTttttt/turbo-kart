//! Coordinator zome of the `player_courses` DNA: publish and fetch courses, and
//! say which one a lobby races.

use hdk::prelude::*;
use holochain_moq_player_course::Course;
use player_courses_integrity::{CourseEntry, EntryTypes, LinkTypes, ALL_COURSES};

const MAX_LISTED: usize = 200;

fn guest(msg: impl std::fmt::Display) -> WasmError {
    wasm_error!(WasmErrorInner::Guest(msg.to_string()))
}

/// holo_hash's parser panics on some malformed text.
fn looks_like(id: &str, prefix: &str) -> bool {
    id.len() == 53
        && id.starts_with(prefix)
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn course_hash(id: &str) -> ExternResult<EntryHash> {
    looks_like(id, "uhCEk")
        .then(|| EntryHash::try_from(id).ok())
        .flatten()
        .ok_or_else(|| guest(format!("{id:?} is not a course id")))
}

fn lobby_hash(id: &str) -> ExternResult<ActionHash> {
    looks_like(id, "uhCkk")
        .then(|| ActionHash::try_from(id).ok())
        .flatten()
        .ok_or_else(|| guest(format!("{id:?} is not a lobby id")))
}

/// Publish a course and return its id (the fingerprint of its content).
#[hdk_extern]
pub fn publish_course(course: Course) -> ExternResult<String> {
    course.validate().map_err(guest)?;
    let entry = CourseEntry { course };
    let hash = hash_entry(&entry)?;
    create_entry(EntryTypes::CourseEntry(entry))?;
    create_link(Path::from(ALL_COURSES).path_entry_hash()?, hash.clone(), LinkTypes::AllCourses, ())?;
    Ok(hash.to_string())
}

/// Published course ids, newest first, each with who listed it.
#[hdk_extern]
pub fn list_courses(_: ()) -> ExternResult<Vec<(String, String)>> {
    let mut links = get_links(
        LinkQuery::try_new(Path::from(ALL_COURSES).path_entry_hash()?, LinkTypes::AllCourses)?,
        GetStrategy::default(),
    )?;
    links.sort_by_key(|l| std::cmp::Reverse(l.timestamp));
    links.truncate(MAX_LISTED);
    Ok(links
        .into_iter()
        .filter_map(|l| Some((l.target.into_entry_hash()?.to_string(), l.author.to_string())))
        .collect())
}

/// The course with this id. What comes back always matches the id.
#[hdk_extern]
pub fn get_course(id: String) -> ExternResult<Option<Course>> {
    let Some(record) = get(course_hash(&id)?, GetOptions::default())? else {
        return Ok(None);
    };
    Ok(record.entry().to_app_option::<CourseEntry>().map_err(guest)?.map(|e| e.course))
}

#[derive(Debug, Serialize, Deserialize)]
pub struct LobbyCourse {
    pub lobby: String,
    pub course: String,
}

/// The host of `lobby` says which course it races.
#[hdk_extern]
pub fn set_lobby_course(input: LobbyCourse) -> ExternResult<()> {
    create_link(lobby_hash(&input.lobby)?, course_hash(&input.course)?, LinkTypes::LobbyToCourse, ())?;
    Ok(())
}

#[derive(Debug, Serialize, Deserialize)]
pub struct LobbyHost {
    pub lobby: String,
    /// The lobby's host, as the `turbo_kart` DNA says.
    pub host: String,
}

/// The course this lobby's host chose first. Anyone else's link is ignored.
#[hdk_extern]
pub fn get_lobby_course(input: LobbyHost) -> ExternResult<Option<String>> {
    let links = get_links(
        LinkQuery::try_new(lobby_hash(&input.lobby)?, LinkTypes::LobbyToCourse)?,
        GetStrategy::default(),
    )?;
    Ok(links
        .into_iter()
        .filter(|l| l.author.to_string() == input.host)
        .min_by_key(|l| l.timestamp)
        .and_then(|l| l.target.into_entry_hash())
        .map(|h| h.to_string()))
}
