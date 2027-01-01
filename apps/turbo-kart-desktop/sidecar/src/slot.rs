//! The application's one `KartNet` (one player, one agent key).
//!
//! Carried over from the frozen Tauri shell's `src-tauri/src/ipc.rs`: one
//! `NetSlot` per process; `net_init` initialises once and later or concurrent
//! calls get the same identity back; a failed attempt leaves the slot empty
//! and retryable; lobby commands before it fail with `not_initialised`. The
//! difference: the slot is built from connections the sidecar opened with
//! provisioned app credentials, not from an admin port.

use async_trait::async_trait;
use base64::Engine;
use holochain_moq_ghost_lap::GhostLap;
use holochain_moq_hdk_bridge::{call_zome, HolochainPeerDirectory, ZomeCaller};
use holochain_moq_kart_net::{CreateLobbyRequest, JoinLobbyRequest, KartNet, LobbyEvent, NetStatus};
use holochain_moq_kart_records::{CourseRow, GhostRow, GhostSaved, LobbyCourse};
use holochain_moq_player_course::Course;
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::sync::{broadcast, OnceCell};

use crate::courses::{failed, lobby_code, LobbyCourses, CARRIER};
use crate::protocol::{Command, IpcError, IpcErrorCode};

/// What the request loop dispatches to. The production implementation is
/// [`NetSlot`]; protocol tests use a scripted one.
#[async_trait]
pub trait Backend: Send + Sync + 'static {
    /// Runs one allowlisted command. On the call that actually initialised,
    /// `net_init` also returns the lobby event receiver to forward.
    async fn handle(
        &self,
        command: Command,
    ) -> Result<(Value, Option<broadcast::Receiver<LobbyEvent>>), IpcError>;
    async fn shutdown(&self) {}
}

/// The two connected apps: the platform app (signed presence and binding reference queries)
/// and a caller of the `turbo_kart` zome.
#[derive(Clone)]
pub struct Parts {
    pub directory: HolochainPeerDirectory,
    pub endpoint: Option<Arc<iroh::Endpoint>>,
    pub kart: Arc<dyn ZomeCaller>,
    /// The signed-results network, when its app is installed.
    pub results: Option<Arc<dyn ZomeCaller>>,
    /// The ghost laps network, when its app is installed.
    pub ghosts: Option<Arc<dyn ZomeCaller>>,
    /// The player courses network, when its app is installed.
    pub courses: Option<Arc<dyn ZomeCaller>>,
    pub zome_calls: Arc<std::sync::atomic::AtomicU64>,
    /// E6.INTERNET network mode (relay + timing tier); `Lan` unless opted in.
    pub mode: crate::netmode::NetMode,
}

pub struct NetSlot {
    parts: Parts,
    net: OnceCell<(KartNet, NetStatus)>,
    presence_at: tokio::sync::Mutex<i64>,
    session: tokio::sync::Mutex<Option<crate::realtime::Session>>,
    binary_tx: tokio::sync::Mutex<Option<tokio::sync::mpsc::Sender<crate::binary::Packet>>>,
    generation: std::sync::atomic::AtomicU32,
    /// The last race this player left before its result was saved.
    ended: tokio::sync::Mutex<Option<crate::result::Ended>>,
    /// The last saved result: (race id, the whole answer). Held across the write, so
    /// two requests for one race cannot both write it.
    saved: tokio::sync::Mutex<Option<(String, Value)>>,
    courses: LobbyCourses,
}

impl NetSlot {
    pub fn new(parts: Parts) -> Self {
        Self {
            parts,
            net: OnceCell::new(),
            presence_at: tokio::sync::Mutex::new(0),
            session: tokio::sync::Mutex::new(None),
            binary_tx: tokio::sync::Mutex::new(None),
            generation: std::sync::atomic::AtomicU32::new(0),
            ended: tokio::sync::Mutex::new(None),
            saved: tokio::sync::Mutex::new(None),
            courses: LobbyCourses::default(),
        }
    }

    pub async fn set_binary(&self, tx: tokio::sync::mpsc::Sender<crate::binary::Packet>) { *self.binary_tx.lock().await = Some(tx); }
    pub async fn binary_send(&self, p: &crate::binary::Packet) -> Result<u64, IpcError> {
        self.session.lock().await.as_mut().ok_or_else(|| IpcError::new(IpcErrorCode::NotInitialised,"no realtime session"))?.send(p)
    }
    pub async fn stop_session(&self) {
        let mut slot = self.session.lock().await;
        if let Some(session) = slot.take() {
            // Leaving the results screen early must not lose the result.
            *self.ended.lock().await = crate::result::Ended::of(&session).ok();
            session.stop().await;
        }
    }
    /// Save this player's result of the race that just ended: the live session's
    /// once the host completed it (nothing is being raced any more), or the one
    /// kept when the session stopped. Only the best lap comes from the renderer.
    /// On a player's course only the signed finishing order is kept: a saved
    /// result would count as a lap of the built-in course that stands in for it.
    async fn save_result(&self, best_lap_ms: Option<u32>) -> Result<Value, IpcError> {
        let mut ended = {
            let slot = self.session.lock().await;
            match slot.as_ref() {
                Some(s) => {
                    let e = crate::result::Ended::of(s)?;
                    if !e.completed { return Err(IpcError::new(IpcErrorCode::RaceNotReady, "the race is still running")); }
                    e
                }
                None => self.ended.lock().await.clone().ok_or_else(|| IpcError::new(IpcErrorCode::NotFound, "no finished race to save"))?,
            }
        };
        let result = ended.result(best_lap_ms)?;
        let mut saved = self.saved.lock().await;
        if let Some((race, answer)) = saved.as_ref() {
            if *race == result.race_id { return Ok(answer.clone()); }
        }
        let race = result.race_id.clone();
        let id = match self.courses.known(&ended.lobby) {
            Some(c) => {
                if let Some(sheet) = &mut ended.sheet { sheet.track_id = c.course; }
                None
            }
            None => Some(self.net()?.result_save(result).await?),
        };
        // The signature is extra: without it the result is still saved, and asking again tries again.
        let signed = match (&self.parts.results, &ended.sheet) {
            (Some(results), Some(sheet)) => match call_zome::<_, holo_hash::EntryHash>(results.as_ref(), "sign_race_sheet", sheet).await {
                Ok(_) => Some(true),
                Err(e) => { eprintln!("kart-net-sidecar: the finishing order was not signed: {e}"); Some(false) }
            },
            _ => None,
        };
        let answer = serde_json::json!({ "result_id": id, "lobby_id": ended.lobby, "signed": signed });
        if signed != Some(false) { *saved = Some((race, answer.clone())); }
        Ok(answer)
    }
    /// Reads allowed beside a completed race (its results screen), never during one.
    async fn nothing_raced(&self) -> Result<(), IpcError> {
        match self.session.lock().await.as_ref() {
            Some(s) if !crate::result::Ended::of(s).is_ok_and(|e| e.completed) => Err(IpcError::new(IpcErrorCode::Busy, "the race is still running")),
            _ => Ok(()),
        }
    }
    /// The ghost laps zome, outside a race.
    async fn ghosts(&self) -> Result<&dyn ZomeCaller, IpcError> {
        self.nothing_raced().await?;
        self.parts.ghosts.as_deref().ok_or_else(|| IpcError::new(IpcErrorCode::NotFound, "ghost laps are not available on this computer"))
    }
    /// The player courses zome, outside a race.
    async fn course_zome(&self) -> Result<&dyn ZomeCaller, IpcError> {
        self.nothing_raced().await?;
        self.parts.courses.as_deref().ok_or_else(|| IpcError::new(IpcErrorCode::NotFound, "player courses are not available on this computer"))
    }
    async fn course(&self, zome: &dyn ZomeCaller, id: &str) -> Result<Course, IpcError> {
        call_zome::<_, Option<Course>>(zome, "get_course", &id).await.map_err(failed)?
            .ok_or_else(|| IpcError::new(IpcErrorCode::NotFound, "nobody online has this course right now"))
    }
    /// A lobby on a player's course: see `courses.rs`.
    async fn create_on_course(&self, mut r: CreateLobbyRequest, course: String) -> Result<Value, IpcError> {
        let zome = self.course_zome().await?;
        self.course(zome, &course).await?;
        let open = r.invite_code.is_none();
        r.invite_code = Some(lobby_code(&course, r.invite_code.as_deref().unwrap_or_default()));
        r.track_id = CARRIER.into();
        let state = self.net()?.lobby_create(r).await?;
        if let Err(e) = self.courses.set(zome, &state.lobby_id, LobbyCourse { course, open }).await {
            // Nobody could join it, or see what it races.
            let _ = self.net()?.lobby_leave(&state.lobby_id).await;
            return Err(e);
        }
        Ok(self.described(json(state)?).await)
    }
    async fn join(&self, mut r: JoinLobbyRequest) -> Result<Value, IpcError> {
        let net = self.net()?;
        let s = net.lobby_get(&r.lobby_id).await?;
        if let Some(c) = self.courses.of(self.parts.courses.as_deref(), &s.lobby_id, &s.host, &s.track_id, s.invite_only).await? {
            r.invite_code = Some(lobby_code(&c.course, r.invite_code.as_deref().unwrap_or_default()));
        }
        Ok(self.described(json(net.lobby_join(r).await?)?).await)
    }
    async fn described(&self, mut lobby: Value) -> Value {
        self.courses.describe(self.parts.courses.as_deref(), &mut lobby).await;
        lobby
    }
    /// The session's status, with the player's course it races (`course_id`), if it does.
    fn status(&self, s: &crate::realtime::Session) -> Value {
        let mut status = s.status(self.parts.zome_calls.load(Ordering::Relaxed));
        if let Some(c) = self.courses.known(&s.admission.lobby) { status["course_id"] = c.course.into(); }
        status
    }
    fn disconnected(&self) -> Value { serde_json::json!({"state":"disconnected","realtime_active":false,"zome_calls":self.parts.zome_calls.load(Ordering::Relaxed)}) }
    fn net(&self) -> Result<&KartNet, IpcError> {
        self.net.get().map(|(k, _)| k).ok_or_else(|| {
            IpcError::new(
                IpcErrorCode::NotInitialised,
                "call net_init before any lobby command",
            )
        })
    }
}

fn control_plane(e: impl std::fmt::Display) -> IpcError {
    IpcError::new(IpcErrorCode::ControlPlane, e.to_string())
}

fn json<T: serde::Serialize>(v: T) -> Result<Value, IpcError> {
    serde_json::to_value(v).map_err(|e| IpcError::new(IpcErrorCode::Internal, e.to_string()))
}

#[async_trait]
impl Backend for NetSlot {
    async fn shutdown(&self) { self.stop_session().await; if let Some(e)=&self.parts.endpoint { e.close().await; } }
    async fn handle(
        &self,
        command: Command,
    ) -> Result<(Value, Option<broadcast::Receiver<LobbyEvent>>), IpcError> {
        // Local operations are serialized with setup. While live, even an
        // uncooperative renderer cannot trigger control-plane polling/writes.
        match &command {
            Command::SessionStop => { self.stop_session().await; return Ok((self.disconnected(),None)); },
            Command::SessionReady => {
                let slot=self.session.lock().await;
                let s=slot.as_ref().ok_or_else(|| IpcError::new(IpcErrorCode::NotInitialised,"no realtime session"))?;
                if let Some(r)=&s.race { r.renderer_ready(); }
                return Ok((self.status(s),None));
            },
            Command::ResultSave { best_lap_ms } => return Ok((self.save_result(*best_lap_ms).await?, None)),
            Command::RaceSignatures { lobbies } => {
                self.nothing_raced().await?;
                let races = match &self.parts.results {
                    Some(r) => call_zome::<_, Vec<holochain_moq_kart_records::RaceSignatures>>(r.as_ref(), "get_race_signatures", lobbies).await.map_err(control_plane)?,
                    None => Vec::new(),
                };
                return Ok((serde_json::json!({ "races": races }), None));
            },
            Command::GhostSave(ghost) => {
                let zome = self.ghosts().await?;
                ghost.validate(holochain_moq_hdk_bridge::unix_now_ms()).map_err(|e| IpcError::new(IpcErrorCode::InvalidInput, e))?;
                return Ok((json(call_zome::<_, GhostSaved>(zome, "save_ghost", ghost).await.map_err(control_plane)?)?, None));
            },
            Command::GhostBoard(input) => {
                let ghosts: Vec<GhostRow> = call_zome(self.ghosts().await?, "get_ghost_board", input).await.map_err(control_plane)?;
                return Ok((serde_json::json!({ "ghosts": ghosts }), None));
            },
            Command::GhostGet { ghost_id } => {
                let found: Option<GhostLap> = call_zome(self.ghosts().await?, "get_ghost", ghost_id).await.map_err(control_plane)?;
                let g = found.ok_or_else(|| IpcError::new(IpcErrorCode::NotFound, "nobody online has this ghost right now"))?;
                let line = base64::engine::general_purpose::STANDARD.encode(&g.line);
                return Ok((serde_json::json!({ "track_id": g.track_id, "class": g.class, "course_version": g.course_version, "character_id": g.character_id, "lap_ms": g.lap_ms, "week": g.week, "line": line }), None));
            },
            Command::CoursePublish(course) => {
                let id: String = call_zome(self.course_zome().await?, "publish_course", course).await.map_err(failed)?;
                return Ok((serde_json::json!({ "course_id": id }), None));
            },
            Command::CourseUnlist { course_id } => {
                call_zome::<_, ()>(self.course_zome().await?, "unlist_course", course_id).await.map_err(failed)?;
                return Ok((serde_json::json!({}), None));
            },
            Command::CourseList(input) => {
                let courses: Vec<CourseRow> = call_zome(self.course_zome().await?, "list_courses", input).await.map_err(failed)?;
                return Ok((serde_json::json!({ "courses": courses }), None));
            },
            Command::CourseGet { course_id } => return Ok((json(self.course(self.course_zome().await?, course_id).await?)?, None)),
            Command::ResultChecks { result_id } => {
                self.nothing_raced().await?;
                return Ok((json(self.net()?.result_checks(result_id).await?)?, None));
            },
            Command::SessionStartNow => {
                let slot=self.session.lock().await;
                let s=slot.as_ref().ok_or_else(|| IpcError::new(IpcErrorCode::NotInitialised,"no realtime session"))?;
                s.race.as_ref().ok_or_else(|| "race control unavailable".to_string()).and_then(|r| r.start_now()).map_err(|e| IpcError::new(IpcErrorCode::NotHost,e))?;
                return Ok((self.status(s),None));
            },
            Command::SessionStatus => {
                let slot=self.session.lock().await;
                return Ok((match slot.as_ref() { Some(s) => self.status(s), None => self.disconnected() },None));
            },
            Command::SessionStart { lobby_id } => {
                let mut slot=self.session.lock().await;
                if let Some(s)=slot.as_ref() {
                    if s.admission.lobby != *lobby_id { return Err(IpcError::new(IpcErrorCode::Busy,"stop the current race session first")); }
                    return Ok((self.status(s),None));
                }
                let tx=self.binary_tx.lock().await.clone().ok_or_else(|| IpcError::new(IpcErrorCode::NotInitialised,"binary channel unavailable"))?;
                let endpoint=self.parts.endpoint.as_ref().ok_or_else(|| IpcError::new(IpcErrorCode::NotInitialised,"endpoint unavailable"))?;
                let admission=self.net()?.session_admission(lobby_id).await?;
                let generation=self.generation.fetch_add(1,Ordering::Relaxed).checked_add(1).ok_or_else(|| IpcError::new(IpcErrorCode::Internal,"IPC generation exhausted"))?;
                // Before racing it is certain which course this is, also after a restart.
                let c=&admission.config;
                self.courses.of(self.parts.courses.as_deref(),lobby_id,&admission.host,&c.track_id,c.access!=holochain_moq_turbo_kart::LobbyAccess::Public).await?;
                let s=crate::realtime::Session::start_with(endpoint,admission,generation,tx,&self.parts.mode)?;
                let status=self.status(&s); *slot=Some(s);
                return Ok((status,None));
            }, _=>{}
        }
        let guard=self.session.lock().await;
        if guard.is_some() {
            if matches!(command,Command::NetInit) {
                let mut status=self.net.get().ok_or_else(|| IpcError::new(IpcErrorCode::NotInitialised,"net_init required"))?.1.clone();status.realtime_active=true;
                return Ok((json(status)?,None));
            }
            return Err(IpcError::new(IpcErrorCode::Busy,"control-plane polling/writes paused during realtime session"));
        }
        // Refresh only at visible control-plane boundaries, at most once/minute.
        // No periodic racing task and no MoQ session exists in E6.1.
        if matches!(command, Command::NetInit | Command::LobbyGet { .. } | Command::RaceGet { .. } | Command::RaceStart { .. }) {
            if let Some(endpoint) = &self.parts.endpoint {
                let mut last = self.presence_at.lock().await;
                let now = holochain_moq_hdk_bridge::unix_now_ms();
                if now - *last >= holochain_moq_protocol::PRESENCE_REFRESH_MS {
                    crate::readiness::publish_with(endpoint, &self.parts.directory, self.parts.mode.relay()).await?;
                    *last = now;
                }
            }
        }
        let value = match command {
            Command::NetInit => {
                let fresh = AtomicBool::new(false);
                let (net, status) = self
                    .net
                    .get_or_try_init(|| async {
                        // Checks both apps are the same agent (agent_mismatch).
                        let r = KartNet::from_parts(
                            self.parts.directory.clone(),
                            self.parts.kart.clone(),
                        )
                        .await?;
                        fresh.store(true, Ordering::SeqCst);
                        Ok::<_, IpcError>(r)
                    })
                    .await?;
                let events = fresh.load(Ordering::SeqCst).then(|| net.lobby_events());
                return Ok((json(status)?, events));
            }
            Command::SessionStart { .. } | Command::SessionStatus | Command::SessionStop | Command::SessionReady | Command::SessionStartNow | Command::ResultSave { .. } | Command::ResultChecks { .. } | Command::RaceSignatures { .. } | Command::GhostSave(_) | Command::GhostBoard(_) | Command::GhostGet { .. } | Command::CoursePublish(_) | Command::CourseUnlist { .. } | Command::CourseList(_) | Command::CourseGet { .. } => unreachable!(),
            Command::RaceStart { lobby_id } => json(self.net()?.race_start(&lobby_id).await?)?,
            Command::RaceGet { lobby_id } => json(self.net()?.race_get(&lobby_id).await?)?,
            Command::LobbyCreate { request, course_id: None } => json(self.net()?.lobby_create(request).await?)?,
            Command::LobbyCreate { request, course_id: Some(c) } => { drop(guard); self.create_on_course(request, c).await? },
            Command::LobbyList { limit } => {
                let mut listings = json(self.net()?.lobby_list(limit).await?)?;
                for l in listings.as_array_mut().into_iter().flatten() {
                    self.courses.describe(self.parts.courses.as_deref(), l).await;
                }
                listings
            }
            Command::LobbyGet { lobby_id } => self.described(json(self.net()?.lobby_get(&lobby_id).await?)?).await,
            Command::LobbyJoin(r) => self.join(r).await?,
            Command::LobbyLeave { lobby_id } => json(self.net()?.lobby_leave(&lobby_id).await?)?,
            Command::OnlineMark => { self.parts.directory.mark_online().await.map_err(control_plane)?; json(serde_json::json!({}))? },
            Command::OnlineCount => json(serde_json::json!({"online": self.parts.directory.count_online().await.map_err(control_plane)?}))?,
            Command::LapBoard { track_id, class, limit } => json(serde_json::json!({"laps": self.net()?.lap_board(&holochain_moq_kart_records::LapBoardInput { track_id, class, limit }).await?}))?,
            Command::DriverResults { player, limit } => json(serde_json::json!({"results": self.net()?.driver_results(&holochain_moq_kart_records::DriverResultsInput { player, limit }).await?}))?,
            Command::PlayerNameSet { name } => { self.parts.directory.set_player_name(&name).await.map_err(control_plane)?; json(serde_json::json!({}))? },
            Command::PlayerNames { agents } => json(serde_json::json!({"names": self.parts.directory.player_names(&agents).await.map_err(control_plane)?}))?,
            Command::PlayerDriverSet { driver } => { self.parts.directory.set_player_driver(&driver).await.map_err(control_plane)?; json(serde_json::json!({}))? },
            Command::PlayerDrivers { agents } => json(serde_json::json!({"drivers": self.parts.directory.player_drivers(&agents).await.map_err(control_plane)?}))?,
        };
        Ok((value, None))
    }
}

#[async_trait]
impl<B: Backend> Backend for Arc<B> {
    async fn handle(&self,c:Command)->Result<(Value,Option<broadcast::Receiver<LobbyEvent>>),IpcError> { (**self).handle(c).await }
    async fn shutdown(&self) { (**self).shutdown().await }
}
