//! Coordinator zome of the `player_courses` DNA: publish and fetch courses, and
//! say which one a lobby races.

use hdk::prelude::*;
use holochain_moq_kart_records::{CourseListInput, CourseRow, LobbyCourse, LobbyHost, SetLobbyCourse, MAX_COURSES_LISTED};
use holochain_moq_player_course::Course;
use player_courses_integrity::{CourseEntry, EntryTypes, LinkTypes, ALL_COURSES};

/// The note on a lobby's link when anyone may join it.
const OPEN: &[u8] = b"open";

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

/// Publish a course and return its id (the fingerprint of its content). Publishing it again
/// changes nothing, or lists it again after `unlist_course`.
#[hdk_extern]
pub fn publish_course(course: Course) -> ExternResult<String> {
    course.validate().map_err(guest)?;
    let entry = CourseEntry { course };
    let hash = hash_entry(&entry)?;
    let id = hash.to_string();
    if !my_links_to(&id)?.is_empty() {
        return Ok(id);
    }
    create_entry(EntryTypes::CourseEntry(entry))?;
    create_link(Path::from(ALL_COURSES).path_entry_hash()?, hash.clone(), LinkTypes::AllCourses, ())?;
    Ok(id)
}

/// Published courses, newest first, each once, under the name of whoever listed it first.
#[hdk_extern]
pub fn list_courses(input: CourseListInput) -> ExternResult<Vec<CourseRow>> {
    let mut seen = std::collections::HashSet::new();
    let mut links = course_links(None)?;
    links.sort_by_key(|l| l.timestamp);
    links.retain(|l| seen.insert(l.target.clone()));
    let mut rows = Vec::new();
    for l in links.into_iter().rev().skip(input.skip as usize).take(input.limit.min(MAX_COURSES_LISTED) as usize) {
        let Some(id) = l.target.into_entry_hash() else { continue };
        let id = id.to_string();
        // Its content may not have arrived yet; the next look shows it.
        let course = get_course(id.clone())?;
        rows.push(CourseRow {
            id,
            author: l.author.to_string(),
            at_ms: l.timestamp.as_millis(),
            format: course.as_ref().map(|c| c.format),
            name: course.map(|c| c.name),
        });
    }
    Ok(rows)
}

fn course_links(author: Option<AgentPubKey>) -> ExternResult<Vec<Link>> {
    let mut query = LinkQuery::try_new(Path::from(ALL_COURSES).path_entry_hash()?, LinkTypes::AllCourses)?;
    if let Some(a) = author {
        query = query.author(a);
    }
    get_links(query, GetStrategy::default())
}

fn my_links_to(id: &str) -> ExternResult<Vec<Link>> {
    let hash = AnyLinkableHash::from(course_hash(id)?);
    let me = agent_info()?.agent_initial_pubkey;
    Ok(course_links(Some(me))?.into_iter().filter(|l| l.target == hash).collect())
}

/// Take this player's course off the list. Whoever has it, or its id, keeps it.
#[hdk_extern]
pub fn unlist_course(id: String) -> ExternResult<()> {
    for l in my_links_to(&id)? {
        delete_link(l.create_link_hash, GetOptions::default())?;
    }
    Ok(())
}

/// The course with this id. What comes back always matches the id.
#[hdk_extern]
pub fn get_course(id: String) -> ExternResult<Option<Course>> {
    let Some(record) = get(course_hash(&id)?, GetOptions::default())? else {
        return Ok(None);
    };
    Ok(record.entry().to_app_option::<CourseEntry>().map_err(guest)?.map(|e| e.course))
}

/// The host of `lobby` says which course it races, and whether anyone may join.
#[hdk_extern]
pub fn set_lobby_course(input: SetLobbyCourse) -> ExternResult<()> {
    let tag: &[u8] = if input.open { OPEN } else { b"" };
    create_link(lobby_hash(&input.lobby)?, course_hash(&input.course)?, LinkTypes::LobbyToCourse, tag.to_vec())?;
    Ok(())
}

/// The course this lobby's host chose first. Anyone else's link is ignored.
#[hdk_extern]
pub fn get_lobby_course(input: LobbyHost) -> ExternResult<Option<LobbyCourse>> {
    let links = get_links(
        LinkQuery::try_new(lobby_hash(&input.lobby)?, LinkTypes::LobbyToCourse)?,
        GetStrategy::default(),
    )?;
    Ok(links
        .into_iter()
        .filter(|l| l.author.to_string() == input.host)
        .min_by_key(|l| l.timestamp)
        .and_then(|l| {
            let open = l.tag.0 == OPEN;
            Some(LobbyCourse { course: l.target.into_entry_hash()?.to_string(), open })
        }))
}
