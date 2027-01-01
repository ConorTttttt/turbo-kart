//! Coordinator zome of the `gaming_directory` DNA (zome name `moq_directory`):
//! the platform's control-plane API - endpoints / presence, streams,
//! sessions, admission proofs and the game registry. No game's records, and
//! nothing media-shaped. The zome knows nothing about MoQ; realtime payload
//! never enters Holochain.
//!
//! Inputs/outputs are `holochain_moq_protocol` types directly (`Peer`,
//! `PeerEndpoint`, `Stream`, `StreamId`), so callers need no second
//! representation. The functions deliberately do *not* pre-check ownership:
//! the integrity zome's validation is the enforcement point and is what the
//! tests exercise.

use hdk::prelude::*;
use holochain_moq_platform::{
    Game, GameKey, GameSummary, GameView, PublishReleaseInput, MAX_GAME_CLAIMS, MAX_GAME_LISTING,
    MAX_RELEASES,
};
use holochain_moq_protocol::{
    agent_verifying_key, resolve_sessions, signing_payload, BindingSignature, Capability,
    EndpointAdvertisement, Peer as ProtoPeer, PeerEndpoint, Session, SessionId,
    SignAdmissionProofInput, SignAdmissionProofOutput, SignedPresence, Stream, StreamId,
};
use moq_directory_integrity::{
    developer_tag, game_path, EntryTypes, GameEntry, GameReleaseEntry, LinkTypes, Peer,
    PeerEndpointEntry, SessionRecord, StreamAdvertisement, UnitEntryTypes, ALL_GAMES_PATH,
};

const ALL_STREAMS_PATH: &str = "streams";
const ALL_SESSIONS_PATH: &str = "sessions";

fn stream_path(id: &StreamId) -> String {
    format!("stream.{id}")
}

fn session_path(id: &SessionId) -> String {
    format!("session.{id}")
}

fn typed_path(path: String) -> ExternResult<TypedPath> {
    Path::from(path).typed(LinkTypes::Anchor)
}

fn now_millis() -> ExternResult<i64> {
    Ok(sys_time()?.as_millis())
}

/// Fetch a record's author and its app entry, if it deserializes as `T`.
fn fetch<T>(hash: ActionHash) -> ExternResult<Option<(AgentPubKey, T)>>
where
    T: TryFrom<SerializedBytes, Error = SerializedBytesError>,
{
    let Some(record) = get(hash, GetOptions::default())? else {
        return Ok(None);
    };
    let author = record.action().author().clone();
    let entry: Option<T> = record
        .entry()
        .to_app_option()
        .map_err(|e| wasm_error!(WasmErrorInner::Guest(e.to_string())))?;
    Ok(entry.map(|e| (author, e)))
}

/// Links, newest first.
fn links_newest_first(base: impl Into<AnyLinkableHash>, lt: LinkTypes) -> ExternResult<Vec<Link>> {
    let mut links = get_links(LinkQuery::try_new(base, lt)?, GetStrategy::default())?;
    links.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
    Ok(links)
}

fn link_target_action(link: &Link) -> Option<ActionHash> {
    link.target.clone().into_action_hash()
}

/// Publish (or rotate) an endpoint. `peer_endpoint.agent` must be the caller
/// - enforced by validation, not here. Also refreshes the caller's `Peer`
/// presence entry (`last_seen`).
#[hdk_extern]
pub fn publish_endpoint(peer_endpoint: PeerEndpoint) -> ExternResult<ActionHash> {
    // Legacy shape: stamped now, no stated expiry.
    store_advertisement(
        EndpointAdvertisement {
            peer_endpoint,
            published_at: now_millis()?,
            expires_at: None,
        },
        None,
    )
}

/// Like `publish_endpoint`, but the caller states `published_at` and an
/// optional `expires_at` (ms since epoch). Incoherent freshness is rejected
/// by validation. An iroh endpoint needs `publish_signed_presence` instead.
#[hdk_extern]
pub fn publish_endpoint_advertisement(ad: EndpointAdvertisement) -> ExternResult<ActionHash> {
    store_advertisement(ad, None)
}

/// Publish an advertisement with its EndpointId's binding signature (required
/// for an iroh endpoint; validation verifies it).
#[hdk_extern]
pub fn publish_signed_presence(p: SignedPresence) -> ExternResult<ActionHash> {
    store_advertisement(p.advertisement, Some(p.binding_signature))
}

fn store_advertisement(
    ad: EndpointAdvertisement,
    binding_signature: Option<BindingSignature>,
) -> ExternResult<ActionHash> {
    let me = agent_info()?.agent_initial_pubkey;
    let peer_endpoint = ad.peer_endpoint.clone();

    let endpoint_hash = create_entry(EntryTypes::PeerEndpointEntry(PeerEndpointEntry {
        peer_endpoint: ad.peer_endpoint,
        published_at: ad.published_at,
        expires_at: ad.expires_at,
        binding_signature,
    }))?;
    create_link(
        me.clone(),
        endpoint_hash.clone(),
        LinkTypes::AgentToEndpoint,
        (),
    )?;

    let peer_hash = create_entry(EntryTypes::Peer(Peer {
        agent: peer_endpoint.agent,
        capabilities: vec![Capability::PublishStream],
        last_seen: now_millis()?,
    }))?;
    create_link(me, peer_hash, LinkTypes::AgentToPeer, ())?;

    Ok(endpoint_hash)
}

/// The agent's endpoint advertisements (newest first) with their freshness
/// fields. Nothing is filtered by expiry here: readers evaluate freshness
/// locally with their own clock.
#[hdk_extern]
pub fn get_endpoint_advertisements(agent: AgentPubKey) -> ExternResult<Vec<EndpointAdvertisement>> {
    let agent_str = agent.to_string();
    let mut ads = Vec::new();
    for link in links_newest_first(agent.clone(), LinkTypes::AgentToEndpoint)? {
        let Some(hash) = link_target_action(&link) else {
            continue;
        };
        if let Some((author, e)) = fetch::<PeerEndpointEntry>(hash)? {
            if author == agent && e.peer_endpoint.agent == agent_str {
                ads.push(e.advertisement());
            }
        }
    }
    Ok(ads)
}

/// Assemble `protocol::Peer` for `agent`: its endpoints (newest first) and
/// the latest presence entry. `None` if the agent has published nothing.
#[hdk_extern]
pub fn get_peer(agent: AgentPubKey) -> ExternResult<Option<ProtoPeer>> {
    let agent_str = agent.to_string();

    let mut endpoints = Vec::new();
    for link in links_newest_first(agent.clone(), LinkTypes::AgentToEndpoint)? {
        let Some(hash) = link_target_action(&link) else {
            continue;
        };
        if let Some((author, e)) = fetch::<PeerEndpointEntry>(hash)? {
            // Defence in depth; validation already guarantees both.
            if author == agent && e.peer_endpoint.agent == agent_str {
                endpoints.push(e.peer_endpoint.endpoint);
            }
        }
    }

    let mut presence = None;
    for link in links_newest_first(agent.clone(), LinkTypes::AgentToPeer)? {
        let Some(hash) = link_target_action(&link) else {
            continue;
        };
        if let Some((author, p)) = fetch::<Peer>(hash)? {
            if author == agent && p.agent == agent_str {
                presence = Some(p);
                break;
            }
        }
    }

    if endpoints.is_empty() && presence.is_none() {
        return Ok(None);
    }
    let (capabilities, last_seen) = presence
        .map(|p| (p.capabilities, p.last_seen))
        .unwrap_or_default();
    Ok(Some(ProtoPeer {
        agent: agent_str,
        endpoints,
        capabilities,
        last_seen,
    }))
}

/// Advertise a stream (metadata only). `stream.owner` must be the caller -
/// enforced by validation. Re-advertising the same id (e.g. a lifecycle
/// change) creates a newer advertisement that supersedes the old one.
#[hdk_extern]
pub fn create_stream(stream: Stream) -> ExternResult<ActionHash> {
    let me = agent_info()?.agent_initial_pubkey;
    let id_path = typed_path(stream_path(&stream.stream_id))?;
    let all_path = typed_path(ALL_STREAMS_PATH.to_string())?;
    id_path.ensure()?;
    all_path.ensure()?;

    let hash = create_entry(EntryTypes::StreamAdvertisement(StreamAdvertisement {
        stream,
    }))?;
    create_link(me, hash.clone(), LinkTypes::AgentToStream, ())?;
    create_link(
        id_path.path_entry_hash()?,
        hash.clone(),
        LinkTypes::StreamIdToStream,
        (),
    )?;
    create_link(
        all_path.path_entry_hash()?,
        hash.clone(),
        LinkTypes::AllStreams,
        (),
    )?;
    Ok(hash)
}

/// Collapse advertisements (given oldest first) to one per stream id: the
/// first publisher of an id owns it; only that owner's later
/// advertisements supersede it.
fn resolve(ads_oldest_first: Vec<(AgentPubKey, Stream)>) -> Vec<Stream> {
    let mut resolved: Vec<(AgentPubKey, Stream)> = Vec::new();
    for (author, stream) in ads_oldest_first {
        if stream.owner != author.to_string() {
            continue; // defence in depth; validation already rejects these
        }
        match resolved
            .iter_mut()
            .find(|(_, s)| s.stream_id == stream.stream_id)
        {
            None => resolved.push((author, stream)),
            Some((owner, existing)) if *owner == author => *existing = stream,
            Some(_) => {}
        }
    }
    resolved.into_iter().map(|(_, s)| s).collect()
}

fn ads_for(base: EntryHash, lt: LinkTypes) -> ExternResult<Vec<(AgentPubKey, Stream)>> {
    let mut links = links_newest_first(base, lt)?;
    links.reverse();
    let mut ads = Vec::new();
    for link in links {
        let Some(hash) = link_target_action(&link) else {
            continue;
        };
        if let Some((author, ad)) = fetch::<StreamAdvertisement>(hash)? {
            ads.push((author, ad.stream));
        }
    }
    Ok(ads)
}

#[hdk_extern]
pub fn get_stream(stream_id: StreamId) -> ExternResult<Option<Stream>> {
    let base = typed_path(stream_path(&stream_id))?.path_entry_hash()?;
    Ok(resolve(ads_for(base, LinkTypes::StreamIdToStream)?)
        .into_iter()
        .next())
}

#[hdk_extern]
pub fn list_streams(_: ()) -> ExternResult<Vec<Stream>> {
    let base = typed_path(ALL_STREAMS_PATH.to_string())?.path_entry_hash()?;
    Ok(resolve(ads_for(base, LinkTypes::AllStreams)?))
}

/// Publish a version of a live application session (metadata only). Creating it,
/// starting it and ending it are each a call with the session in its new state;
/// `session.publisher` must be the caller (enforced by validation, as is coherence).
/// Readers resolve the versions, so a later version by the same publisher replaces an
/// earlier one and nothing follows `Ended`.
#[hdk_extern]
pub fn publish_session(session: Session) -> ExternResult<ActionHash> {
    let id_path = typed_path(session_path(&session.session_id))?;
    let all_path = typed_path(ALL_SESSIONS_PATH.to_string())?;
    id_path.ensure()?;
    all_path.ensure()?;

    let hash = create_entry(EntryTypes::SessionRecord(SessionRecord { session }))?;
    create_link(
        id_path.path_entry_hash()?,
        hash.clone(),
        LinkTypes::SessionIdToSession,
        (),
    )?;
    create_link(
        all_path.path_entry_hash()?,
        hash.clone(),
        LinkTypes::AllSessions,
        (),
    )?;
    Ok(hash)
}

/// Session versions hanging off `base`, oldest first, resolved to one per id.
fn sessions_for(base: EntryHash, lt: LinkTypes) -> ExternResult<Vec<Session>> {
    let mut links = links_newest_first(base, lt)?;
    links.reverse();
    let mut versions = Vec::new();
    for link in links {
        let Some(hash) = link_target_action(&link) else {
            continue;
        };
        if let Some((author, rec)) = fetch::<SessionRecord>(hash)? {
            // Defence in depth; validation already guarantees it.
            if rec.session.publisher == author.to_string() {
                versions.push(rec.session);
            }
        }
    }
    Ok(resolve_sessions(versions))
}

/// The current state of one session, whatever it is (`None` if never published).
#[hdk_extern]
pub fn get_session(session_id: SessionId) -> ExternResult<Option<Session>> {
    let base = typed_path(session_path(&session_id))?.path_entry_hash()?;
    Ok(sessions_for(base, LinkTypes::SessionIdToSession)?
        .into_iter()
        .next())
}

/// Every session whose current state is `Live`. Ended sessions are not listed; they
/// are not deleted either.
#[hdk_extern]
pub fn list_live_sessions(_: ()) -> ExternResult<Vec<Session>> {
    let base = typed_path(ALL_SESSIONS_PATH.to_string())?.path_entry_hash()?;
    Ok(sessions_for(base, LinkTypes::AllSessions)?
        .into_iter()
        .filter(|s| s.is_live())
        .collect())
}

/// Stage 14F: prove this agent's admission to a private screen-share session. See
/// `holochain_moq_protocol::admission::{SignAdmissionProofInput, SignAdmissionProofOutput}`
/// for why signing must happen inside a zome call (never via the client's own
/// zome-call-signing credentials) and for the exact wire shape shared with
/// `crates/hdk-bridge`. No media, no realtime state, nothing beyond one signature
/// crosses this boundary.
#[hdk_extern]
pub fn sign_admission_proof(
    input: SignAdmissionProofInput,
) -> ExternResult<SignAdmissionProofOutput> {
    let agent = agent_info()?.agent_initial_pubkey;
    let agent_b64 = agent.to_string();
    let verifying = agent_verifying_key(&agent_b64).map_err(|e| {
        wasm_error!(WasmErrorInner::Guest(format!(
            "this agent's own key is not well-formed: {e}"
        )))
    })?;
    let payload = signing_payload(input.session_id, &input.challenge, &verifying);
    let signature = sign_raw(agent, payload.into_vec())?;
    Ok(SignAdmissionProofOutput {
        agent: agent_b64,
        signature: signature.0,
    })
}

// ---------------------------------------------------------------------------
// Presence reads (bounded) and the game registry.
// ---------------------------------------------------------------------------

fn guest(msg: impl std::fmt::Display) -> WasmError {
    wasm_error!(WasmErrorInner::Guest(msg.to_string()))
}

fn path_hash(path: &str) -> ExternResult<AnyLinkableHash> {
    Ok(Path::from(path).path_entry_hash()?.into())
}

/// `agent`'s newest endpoint advertisements, at most `MAX_RECENT_ADS`,
/// unfiltered by expiry (readers judge freshness with their own clock). What
/// a game's race setup reads for each member.
#[hdk_extern]
pub fn get_recent_endpoint_advertisements(
    agent: AgentPubKey,
) -> ExternResult<Vec<EndpointAdvertisement>> {
    let agent_str = agent.to_string();
    let mut ads = Vec::new();
    for link in links_newest_first(agent.clone(), LinkTypes::AgentToEndpoint)?
        .into_iter()
        .take(holochain_moq_protocol::MAX_RECENT_ADS)
    {
        let Some(hash) = link_target_action(&link) else {
            continue;
        };
        if let Some((author, e)) = fetch::<PeerEndpointEntry>(hash)? {
            if author == agent && e.peer_endpoint.agent == agent_str {
                ads.push(e.advertisement());
            }
        }
    }
    Ok(ads)
}

/// Width of one online-count bucket. An open app marks itself at least once
/// per bucket (the desktop every 60 s), so the current and previous buckets
/// hold everyone seen in the last 2-4 minutes.
const ONLINE_BUCKET_MS: i64 = 120_000;

fn online_path(bucket: i64) -> ExternResult<AnyLinkableHash> {
    path_hash(&format!("online.{bucket}"))
}

/// Count the caller as online in the current bucket: an `Anchor` link from
/// `online.<bucket>` to the caller's own key (no integrity change, so the
/// DNA hash is unchanged). Repeats are harmless: readers count distinct
/// authors.
#[hdk_extern]
pub fn mark_online(_: ()) -> ExternResult<()> {
    let me = agent_info()?.agent_initial_pubkey;
    let bucket = now_millis()? / ONLINE_BUCKET_MS;
    create_link(online_path(bucket)?, me, LinkTypes::Anchor, ())?;
    Ok(())
}

/// How many *other* agents marked themselves online in the current or
/// previous bucket. Only links whose target is their author's own key count
/// (`Anchor` links are not validated). Approximate by design: clock skew and
/// DHT propagation shift it by a bucket.
#[hdk_extern]
pub fn count_online(_: ()) -> ExternResult<u32> {
    let me = agent_info()?.agent_initial_pubkey;
    let bucket = now_millis()? / ONLINE_BUCKET_MS;
    let mut others = std::collections::HashSet::new();
    for b in [bucket - 1, bucket] {
        let query = LinkQuery::try_new(online_path(b)?, LinkTypes::Anchor)?;
        for link in get_links(query, GetStrategy::default())? {
            if link.author != me && link.target.into_agent_pub_key().as_ref() == Some(&link.author) {
                others.insert(link.author);
            }
        }
    }
    Ok(others.len() as u32)
}

/// Longest player name: characters, and UTF-8 bytes.
const MAX_PLAYER_NAME_CHARS: usize = 16;
const MAX_PLAYER_NAME_BYTES: usize = 64;
/// Most agents one `get_player_names` call may ask about.
const MAX_PLAYER_NAME_LOOKUP: usize = 64;
const PLAYER_NAME_TAG: &[u8] = b"player_name:";

/// Whether `name` can be shown as it is: no outer spaces, no control or
/// text-direction characters, within the length limits.
fn is_player_name(name: &str) -> bool {
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
    };
    !name.is_empty()
        && name.trim() == name
        && name.len() <= MAX_PLAYER_NAME_BYTES
        && name.chars().count() <= MAX_PLAYER_NAME_CHARS
        && !name.chars().any(hidden)
}

/// The newest text `agent` wrote about itself under `prefix`. See `set_own_text`.
fn own_text(agent: &AgentPubKey, prefix: &[u8], strategy: GetStrategy) -> ExternResult<Option<String>> {
    let query = LinkQuery::try_new(agent.clone(), LinkTypes::Anchor)?
        .author(agent.clone())
        .tag_prefix(LinkTag::new(prefix));
    let newest = get_links(query, strategy)?
        .into_iter()
        .filter(|link| link.author == *agent)
        .max_by_key(|link| link.timestamp);
    Ok(newest.and_then(|link| String::from_utf8(link.tag.0[prefix.len()..].to_vec()).ok()))
}

/// Write `text` about the caller under `prefix`, unless it is what stands there already.
/// Stored as an `Anchor` link from the caller's key to itself with the text in
/// its tag (no integrity change, so the DNA hash is unchanged). The newest one counts.
fn set_own_text(prefix: &[u8], text: &str) -> ExternResult<()> {
    let me = agent_info()?.agent_initial_pubkey;
    if own_text(&me, prefix, GetStrategy::Local)?.unwrap_or_default() == text {
        return Ok(());
    }
    create_link(me.clone(), me, LinkTypes::Anchor, LinkTag::new([prefix, text.as_bytes()].concat()))?;
    Ok(())
}

fn own_texts(agents: Vec<AgentPubKey>, prefix: &[u8], valid: fn(&str) -> bool) -> ExternResult<Vec<Option<String>>> {
    if agents.len() > MAX_PLAYER_NAME_LOOKUP {
        return Err(wasm_error!(WasmErrorInner::Guest(format!(
            "at most {MAX_PLAYER_NAME_LOOKUP} agents per call"
        ))));
    }
    agents
        .iter()
        .map(|agent| Ok(own_text(agent, prefix, GetStrategy::default())?.filter(|text| valid(text))))
        .collect()
}

/// Set the name other players see for the caller; an empty name removes it.
/// Names are not unique: the agent key stays the identity.
#[hdk_extern]
pub fn set_player_name(name: String) -> ExternResult<()> {
    if !name.is_empty() && !is_player_name(&name) {
        return Err(wasm_error!(WasmErrorInner::Guest(format!(
            "a player name is 1 to {MAX_PLAYER_NAME_CHARS} characters, without outer spaces or control characters"
        ))));
    }
    set_own_text(PLAYER_NAME_TAG, &name)
}

/// The names of `agents`, in the same order; `None` for an agent without one.
/// `Anchor` links are not validated, so only an agent's own links are read.
#[hdk_extern]
pub fn get_player_names(agents: Vec<AgentPubKey>) -> ExternResult<Vec<Option<String>>> {
    own_texts(agents, PLAYER_NAME_TAG, is_player_name)
}

/// Longest id of a driver (who sits in a player's kart; only a look).
const MAX_PLAYER_DRIVER_LEN: usize = 16;
const PLAYER_DRIVER_TAG: &[u8] = b"player_driver:";

/// Shape only: the game knows which drivers exist, so a new one needs no change here.
fn is_player_driver(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_PLAYER_DRIVER_LEN
        && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// Set the driver other players see in the caller's kart. Kept like the name.
#[hdk_extern]
pub fn set_player_driver(driver: String) -> ExternResult<()> {
    if !is_player_driver(&driver) {
        return Err(wasm_error!(WasmErrorInner::Guest(format!(
            "a driver id is 1 to {MAX_PLAYER_DRIVER_LEN} characters of a-z, 0-9 and _"
        ))));
    }
    set_own_text(PLAYER_DRIVER_TAG, &driver)
}

/// The drivers of `agents`, in the same order; `None` for an agent that has not chosen one.
#[hdk_extern]
pub fn get_player_drivers(agents: Vec<AgentPubKey>) -> ExternResult<Vec<Option<String>>> {
    own_texts(agents, PLAYER_DRIVER_TAG, is_player_driver)
}

/// Register a game under the caller's key (`game.developer` must be the
/// caller, and the caller must not have registered this `game_id` before -
/// both validation). Other developers' games with the same id are different
/// games.
#[hdk_extern]
pub fn register_game(game: Game) -> ExternResult<ActionHash> {
    game.validate().map_err(guest)?;
    let me = agent_info()?.agent_initial_pubkey;
    let id_path = game_path(&game.game_id);
    let hash = create_entry(EntryTypes::GameEntry(GameEntry { game }))?;
    create_link(
        path_hash(&id_path)?,
        hash.clone(),
        LinkTypes::GameIdToGame,
        developer_tag(&me),
    )?;
    create_link(
        path_hash(ALL_GAMES_PATH)?,
        hash.clone(),
        LinkTypes::AllGames,
        (),
    )?;
    Ok(hash)
}

/// Publish the next release of a registered game. Only the game's developer
/// may, and only a strictly newer version than the game's latest release
/// (validation). The predecessor is found on the caller's own chain.
#[hdk_extern]
pub fn publish_release(input: PublishReleaseInput) -> ExternResult<ActionHash> {
    input.release.validate().map_err(guest)?;
    let base = moq_directory_integrity::parse_action_hash(&input.game)
        .ok_or_else(|| guest(format!("{:?} is not a game id", input.game)))?;
    let previous = latest_own_release(&input.game)?.unwrap_or_else(|| input.game.clone());
    let hash = create_entry(EntryTypes::GameReleaseEntry(GameReleaseEntry {
        game: input.game,
        previous,
        release: input.release,
    }))?;
    create_link(base, hash.clone(), LinkTypes::GameToRelease, ())?;
    Ok(hash)
}

/// The caller's newest release of `game` on its own chain (base64 hash).
fn latest_own_release(game: &str) -> ExternResult<Option<String>> {
    let filter = ChainQueryFilter::new()
        .entry_type(UnitEntryTypes::GameReleaseEntry.try_into()?)
        .include_entries(true);
    for record in query(filter)?.into_iter().rev() {
        let e: Option<GameReleaseEntry> = record.entry().to_app_option().map_err(guest)?;
        if e.is_some_and(|e| e.game == game) {
            return Ok(Some(record.action_address().to_string()));
        }
    }
    Ok(None)
}

/// A game entry's (hash, action seq, time, game), if its author is the developer.
fn read_game(hash: ActionHash) -> ExternResult<Option<(ActionHash, u32, i64, Game)>> {
    let Some(record) = get(hash.clone(), GetOptions::default())? else {
        return Ok(None);
    };
    let seq = record.action().action_seq();
    let at = record.action().timestamp().as_millis();
    let author = record.action().author().to_string();
    let entry: Option<GameEntry> = record.entry().to_app_option().map_err(guest)?;
    Ok(entry
        .filter(|e| e.game.developer == author)
        .map(|e| (hash, seq, at, e.game)))
}

fn summary((hash, _, at, game): (ActionHash, u32, i64, Game)) -> GameSummary {
    GameSummary {
        id: hash.to_string(),
        game,
        registered_at: at,
    }
}

/// The game `key` names (that developer's registration of that id) and its
/// releases, newest version first, at most `MAX_RELEASES`. Reads only the
/// developer's own registry links, so other registrations of the id cost
/// nothing and cannot hide it.
#[hdk_extern]
pub fn get_game(key: GameKey) -> ExternResult<Option<GameView>> {
    if !holochain_moq_platform::valid_game_id(&key.game_id) {
        return Err(guest(format!("{:?} is not a game id", key.game_id)));
    }
    let developer = AgentPubKey::try_from(key.developer.as_str())
        .map_err(|_| guest(format!("{:?} is not an agent key", key.developer)))?;
    let query = LinkQuery::try_new(
        path_hash(&game_path(&key.game_id))?,
        LinkTypes::GameIdToGame,
    )?
    .tag_prefix(developer_tag(&developer));
    // Validation allows one registration per (developer, id); should a
    // validator still see two, the earlier one on the developer's chain wins.
    let mut owner: Option<(ActionHash, u32, i64, Game)> = None;
    for link in get_links(query, GetStrategy::default())?
        .into_iter()
        .take(MAX_GAME_CLAIMS)
    {
        let Some(h) = link_target_action(&link) else {
            continue;
        };
        if let Some(g) = read_game(h)? {
            if g.3.key() == key && owner.as_ref().is_none_or(|o| g.1 < o.1) {
                owner = Some(g);
            }
        }
    }
    let Some((hash, _, registered_at, game)) = owner else {
        return Ok(None);
    };
    let mut releases = Vec::new();
    for link in links_newest_first(hash.clone(), LinkTypes::GameToRelease)?
        .into_iter()
        .take(MAX_RELEASES)
    {
        let Some(h) = link_target_action(&link) else {
            continue;
        };
        if let Some((author, e)) = fetch::<GameReleaseEntry>(h)? {
            if author.to_string() == game.developer && e.release.game_id == game.game_id {
                releases.push(e.release);
            }
        }
    }
    releases.sort_by(|a, b| b.version.cmp(&a.version));
    releases.dedup_by(|a, b| a.version == b.version);
    Ok(Some(GameView {
        id: hash.to_string(),
        game,
        registered_at,
        releases,
    }))
}

/// Every developer's registration of `game_id`, ordered by developer key (no
/// ranking: none of them is "the" game), at most `MAX_GAME_CLAIMS`.
#[hdk_extern]
pub fn find_games(game_id: String) -> ExternResult<Vec<GameSummary>> {
    if !holochain_moq_platform::valid_game_id(&game_id) {
        return Err(guest(format!("{game_id:?} is not a game id")));
    }
    let mut links = get_links(
        LinkQuery::try_new(path_hash(&game_path(&game_id))?, LinkTypes::GameIdToGame)?,
        GetStrategy::default(),
    )?;
    links.sort_by(|a, b| {
        a.tag
            .0
            .cmp(&b.tag.0)
            .then(a.create_link_hash.cmp(&b.create_link_hash))
    });
    let mut out: Vec<GameSummary> = Vec::new();
    for link in links.into_iter().take(2 * MAX_GAME_CLAIMS) {
        if out.len() >= MAX_GAME_CLAIMS {
            break;
        }
        let Some(h) = link_target_action(&link) else {
            continue;
        };
        if let Some(g) = read_game(h)? {
            if g.3.game_id == game_id && !out.iter().any(|o| o.key() == g.3.key()) {
                out.push(summary(g));
            }
        }
    }
    Ok(out)
}

/// Registered games, one line per `(developer, game_id)`, at most
/// `min(limit, MAX_GAME_LISTING)`.
#[hdk_extern]
pub fn list_games(limit: u32) -> ExternResult<Vec<GameSummary>> {
    let limit = limit.min(MAX_GAME_LISTING) as usize;
    let mut links = get_links(
        LinkQuery::try_new(path_hash(ALL_GAMES_PATH)?, LinkTypes::AllGames)?,
        GetStrategy::default(),
    )?;
    links.sort_by(|a, b| a.timestamp.cmp(&b.timestamp));
    let mut out: Vec<GameSummary> = Vec::new();
    for link in links.into_iter().take(4 * MAX_GAME_LISTING as usize) {
        if out.len() >= limit {
            break;
        }
        let Some(h) = link_target_action(&link) else {
            continue;
        };
        if let Some(g) = read_game(h)? {
            if !out.iter().any(|o| o.key() == g.3.key()) {
                out.push(summary(g));
            }
        }
    }
    Ok(out)
}


/// Control-plane reference lookup: a signed, agent-authored endpoint record.
/// Read-only; no game semantics or change to the directory integrity schema.
#[hdk_extern]
pub fn get_endpoint_binding(hash: ActionHash) -> ExternResult<Option<SignedPresence>> {
    Ok(fetch::<PeerEndpointEntry>(hash)?.and_then(|(author, e)| {
        if author.to_string() != e.peer_endpoint.agent { return None; }
        let binding_signature = e.binding_signature?;
        Some(SignedPresence { advertisement: e.advertisement(), binding_signature })
    }))
}

#[hdk_extern]
pub fn get_recent_endpoint_bindings(agent: AgentPubKey) -> ExternResult<Vec<(String, SignedPresence)>> {
    let mut out = Vec::new();
    for link in links_newest_first(agent.clone(), LinkTypes::AgentToEndpoint)?.into_iter().take(holochain_moq_protocol::MAX_RECENT_ADS) {
        let Some(hash) = link_target_action(&link) else { continue; };
        if let Some(p) = get_endpoint_binding(hash.clone())? {
            if p.advertisement.peer_endpoint.agent == agent.to_string() { out.push((hash.to_string(), p)); }
        }
    }
    Ok(out)
}
