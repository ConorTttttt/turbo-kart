//! Protocol v1 between Electron main and the sidecar (see `../README.md`):
//! length-prefixed JSON frames, a fixed set of message types, and the command
//! allowlist with typed, closed argument shapes.

use base64::Engine;
use holochain_moq_ghost_lap::GhostLap;
use holochain_moq_kart_net::{
    CreateLobbyRequest, JoinLobbyRequest, LobbyEvent, NetError, NetErrorCode,
};
use holochain_moq_kart_records::{CourseListInput, GhostBoardInput, MAX_COURSES_LISTED};
use holochain_moq_player_course::Course;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub const PROTOCOL_VERSION: u32 = 1;
/// Largest frame either side accepts (bytes of JSON).
pub const MAX_FRAME_BYTES: usize = 64 * 1024;
/// Requests the sidecar works on at once; more are answered `busy`.
pub const MAX_IN_FLIGHT: usize = 16;
/// The sidecar's own bound on one command (main's is longer).
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(25);
/// From connecting to receiving `provision`.
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(300);
/// Most lobbies one `lobby_list` asks for (the DNA bounds it again).
pub const MAX_LIST_LIMIT: u32 = 50;
/// The websocket `Origin` the dedicated app interfaces allow.
pub const SIDECAR_ORIGIN: &str = "turbo-kart-sidecar";

// ------------------------------------------------------------------ errors

/// A failure as main receives it. kart-net's codes pass through unchanged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IpcError {
    pub code: IpcErrorCode,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IpcErrorCode {
    // kart-net's NetErrorCode, unchanged.
    InvalidInput,
    NotFound,
    AgentMismatch,
    ControlPlane,
    NotHost,
    RaceNotReady,
    /// A lobby command before a successful `net_init`.
    NotInitialised,
    /// A command outside the allowlist.
    UnknownCommand,
    /// Malformed JSON, wrong argument shape, duplicate in-flight id.
    BadRequest,
    /// Too many requests in flight.
    Busy,
    /// The command did not finish within [`REQUEST_TIMEOUT`].
    Timeout,
    Internal,
}

impl IpcError {
    pub fn new(code: IpcErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl From<NetError> for IpcError {
    fn from(e: NetError) -> Self {
        let code = match e.code {
            NetErrorCode::InvalidInput => IpcErrorCode::InvalidInput,
            NetErrorCode::NotFound => IpcErrorCode::NotFound,
            NetErrorCode::AgentMismatch => IpcErrorCode::AgentMismatch,
            NetErrorCode::ControlPlane => IpcErrorCode::ControlPlane,
            NetErrorCode::NotHost => IpcErrorCode::NotHost,
            NetErrorCode::RaceNotReady => IpcErrorCode::RaceNotReady,
        };
        Self::new(code, e.message)
    }
}

// ---------------------------------------------------------------- messages

/// Sidecar → main.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Outgoing {
    Hello {
        protocol: u32,
        /// The session key main gave on stdin, hex.
        session_key: String,
        /// The public half of the zome-call signing key (an `AgentPubKey`).
        signing_key: String,
    },
    Ready,
    Fatal {
        error: IpcError,
    },
    Response {
        id: Option<u64>,
        #[serde(flatten)]
        outcome: Outcome,
    },
    Event {
        event: LobbyEvent,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Result(Value),
    Error(IpcError),
}

/// What main provisions for one app.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppAccess {
    pub app_port: u16,
    /// A single-use app authentication token.
    pub token: Vec<u8>,
    /// The secret of the capability assigned to this sidecar's signing key
    /// (absent: no zome calls on this app).
    #[serde(default)]
    pub cap_secret: Option<Vec<u8>>,
}

impl std::fmt::Debug for AppAccess {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never print credentials.
        f.debug_struct("AppAccess")
            .field("app_port", &self.app_port)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Provision {
    pub protocol: u32,
    pub origin: String,
    pub platform: AppAccess,
    pub kart: AppAccess,
    /// The signed-results app; absent when it is not installed.
    #[serde(default)]
    pub results: Option<AppAccess>,
    /// The ghost laps app; absent when it is not installed.
    #[serde(default)]
    pub ghosts: Option<AppAccess>,
    /// The player courses app; absent when it is not installed.
    #[serde(default)]
    pub courses: Option<AppAccess>,
    #[serde(default)]
    pub endpoint_key_path: Option<String>,
    #[serde(default)]
    pub binary_enabled: bool,
}

/// Main → sidecar.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Incoming {
    Provision(Provision),
    Request {
        id: u64,
        command: String,
        #[serde(default)]
        args: Value,
    },
    Shutdown,
}

// ------------------------------------------------------------------ commands

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Empty {}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListArgs {
    pub limit: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LobbyIdArgs {
    pub lobby_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlayerNameArgs {
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlayerDriverArgs {
    pub driver: String,
}

/// The one thing the renderer adds to a saved result; the sidecar takes the
/// rest from the race itself and checks this against it (`result.rs`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResultSaveArgs {
    #[serde(default)]
    pub best_lap_ms: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResultIdArgs {
    pub result_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LapBoardArgs {
    pub track_id: String,
    pub class: String,
    pub limit: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DriverResultsArgs {
    pub player: String,
    pub limit: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RaceSignaturesArgs {
    pub lobbies: Vec<String>,
}

/// A lap with its line (base64). The ghost network's rules judge it again.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GhostSaveArgs {
    pub track_id: String,
    pub class: String,
    pub course_version: u16,
    pub character_id: String,
    pub lap_ms: u32,
    #[serde(default)]
    pub week: Option<u32>,
    pub line: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CoursePublishArgs {
    pub format: u16,
    pub name: String,
    pub data: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GhostBoardArgs {
    pub track_id: String,
    pub class: String,
    pub course_version: u16,
    #[serde(default)]
    pub week: Option<u32>,
    pub limit: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CourseListArgs {
    pub skip: u32,
    pub limit: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GhostIdArgs {
    pub ghost_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CourseIdArgs {
    pub course_id: String,
}

/// Most agents one `player_names` or `player_drivers` may ask about (the DNA's own limit).
pub const MAX_PLAYER_NAMES: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentsArgs {
    pub agents: Vec<String>,
}

/// `CreateLobbyRequest` with unknown fields refused.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateArgs {
    pub name: String,
    pub capacity: u8,
    pub track_id: String,
    pub class: String,
    pub laps: u8,
    pub character_id: String,
    #[serde(default)]
    pub invite_code: Option<String>,
    #[serde(default)]
    pub relay_urls: Vec<String>,
    /// Race this player-built course; `track_id` is then not used.
    #[serde(default)]
    pub course_id: Option<String>,
}

/// `JoinLobbyRequest` with unknown fields refused.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JoinArgs {
    pub lobby_id: String,
    pub character_id: String,
    #[serde(default)]
    pub invite_code: Option<String>,
}

/// The allowlist. Nothing outside it is ever dispatched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    NetInit,
    LobbyCreate { request: CreateLobbyRequest, course_id: Option<String> },
    LobbyList { limit: u32 },
    LobbyGet { lobby_id: String },
    LobbyJoin(JoinLobbyRequest),
    LobbyLeave { lobby_id: String },
    RaceStart { lobby_id: String },
    RaceGet { lobby_id: String },
    SessionStart { lobby_id: String },
    SessionStatus,
    SessionStop,
    /// E6.4: the renderer's race scene is loaded (readiness for the start schedule).
    SessionReady,
    /// Host: start without the players who are not ready yet.
    SessionStartNow,
    /// Count this player as online (main's timer only; not a renderer channel).
    OnlineMark,
    /// How many other players are online.
    OnlineCount,
    /// The name other players see for this one (empty: none).
    PlayerNameSet { name: String },
    /// The names of these agents.
    PlayerNames { agents: Vec<String> },
    /// The driver other players see in this one's kart.
    PlayerDriverSet { driver: String },
    /// The drivers of these agents.
    PlayerDrivers { agents: Vec<String> },
    /// Save this player's result of the race that just ended.
    ResultSave { best_lap_ms: Option<u32> },
    /// How many other computers have checked a saved result.
    ResultChecks { result_id: String },
    /// Each driver's fastest lap on a course.
    LapBoard { track_id: String, class: String, limit: u32 },
    /// One driver's latest saved results.
    DriverResults { player: String, limit: u32 },
    /// Who signed the finishing order of these races (lobby ids).
    RaceSignatures { lobbies: Vec<String> },
    /// Save a lap and its line, if it is this player's fastest.
    GhostSave(GhostLap),
    /// Each driver's fastest saved lap on a course, or in a week's challenge.
    GhostBoard(GhostBoardInput),
    /// One saved lap with its line.
    GhostGet { ghost_id: String },
    /// Share a course this player built.
    CoursePublish(Course),
    /// Take this player's own course off the list.
    CourseUnlist { course_id: String },
    /// Shared courses, newest first.
    CourseList(CourseListInput),
    /// One shared course.
    CourseGet { course_id: String },
}

pub const COMMANDS: [&str; 31] = [
    "net_init",
    "lobby_create",
    "lobby_list",
    "lobby_get",
    "lobby_join",
    "lobby_leave",
    "race_start",
    "race_get",
    "session_start",
    "session_status",
    "session_stop",
    "session_ready",
    "session_start_now",
    "online_mark",
    "online_count",
    "player_name_set",
    "player_names",
    "player_driver_set",
    "player_drivers",
    "result_save",
    "result_checks",
    "lap_board",
    "driver_results",
    "race_signatures",
    "ghost_save",
    "ghost_board",
    "ghost_get",
    "course_publish",
    "course_unlist",
    "course_list",
    "course_get",
];

impl Command {
    pub fn parse(command: &str, args: Value) -> Result<Self, IpcError> {
        // `null` / absent args read as `{}`.
        let args = if args.is_null() {
            Value::Object(Default::default())
        } else {
            args
        };
        fn typed<T: serde::de::DeserializeOwned>(cmd: &str, v: Value) -> Result<T, IpcError> {
            serde_json::from_value(v)
                .map_err(|e| IpcError::new(IpcErrorCode::BadRequest, format!("{cmd}: {e}")))
        }
        Ok(match command {
            "net_init" => {
                typed::<Empty>(command, args)?;
                Self::NetInit
            }
            "lobby_create" => {
                let a: CreateArgs = typed(command, args)?;
                Self::LobbyCreate {
                    request: CreateLobbyRequest {
                        name: a.name,
                        capacity: a.capacity,
                        track_id: a.track_id,
                        class: a.class,
                        laps: a.laps,
                        character_id: a.character_id,
                        invite_code: a.invite_code,
                        relay_urls: a.relay_urls,
                    },
                    course_id: a.course_id,
                }
            }
            "lobby_list" => {
                let a: ListArgs = typed(command, args)?;
                Self::LobbyList {
                    limit: a.limit.min(MAX_LIST_LIMIT),
                }
            }
            "lobby_get" => Self::LobbyGet {
                lobby_id: typed::<LobbyIdArgs>(command, args)?.lobby_id,
            },
            "lobby_join" => {
                let a: JoinArgs = typed(command, args)?;
                Self::LobbyJoin(JoinLobbyRequest {
                    lobby_id: a.lobby_id,
                    character_id: a.character_id,
                    invite_code: a.invite_code,
                })
            }
            "session_start" => Self::SessionStart { lobby_id: typed::<LobbyIdArgs>(command, args)?.lobby_id },
            "session_status" => { typed::<Empty>(command,args)?; Self::SessionStatus },
            "session_stop" => { typed::<Empty>(command,args)?; Self::SessionStop },
            "session_ready" => { typed::<Empty>(command,args)?; Self::SessionReady },
            "session_start_now" => { typed::<Empty>(command,args)?; Self::SessionStartNow },
            "online_mark" => { typed::<Empty>(command,args)?; Self::OnlineMark },
            "online_count" => { typed::<Empty>(command,args)?; Self::OnlineCount },
            "player_name_set" => Self::PlayerNameSet { name: typed::<PlayerNameArgs>(command, args)?.name },
            "player_driver_set" => Self::PlayerDriverSet { driver: typed::<PlayerDriverArgs>(command, args)?.driver },
            "player_names" | "player_drivers" => {
                let agents = typed::<AgentsArgs>(command, args)?.agents;
                if agents.len() > MAX_PLAYER_NAMES {
                    return Err(IpcError::new(IpcErrorCode::BadRequest, format!("{command}: at most {MAX_PLAYER_NAMES} agents")));
                }
                if command == "player_names" { Self::PlayerNames { agents } } else { Self::PlayerDrivers { agents } }
            }
            "result_save" => Self::ResultSave { best_lap_ms: typed::<ResultSaveArgs>(command, args)?.best_lap_ms },
            "result_checks" => Self::ResultChecks { result_id: typed::<ResultIdArgs>(command, args)?.result_id },
            "lap_board" => {
                let a: LapBoardArgs = typed(command, args)?;
                Self::LapBoard { track_id: a.track_id, class: a.class, limit: a.limit.min(MAX_LIST_LIMIT) }
            }
            "driver_results" => {
                let a: DriverResultsArgs = typed(command, args)?;
                Self::DriverResults { player: a.player, limit: a.limit.min(MAX_LIST_LIMIT) }
            }
            "race_signatures" => {
                let lobbies = typed::<RaceSignaturesArgs>(command, args)?.lobbies;
                if lobbies.len() > holochain_moq_kart_records::MAX_SIGNATURE_RACES {
                    return Err(IpcError::new(IpcErrorCode::InvalidInput, "too many races"));
                }
                Self::RaceSignatures { lobbies }
            }
            "ghost_save" => {
                let a: GhostSaveArgs = typed(command, args)?;
                let line = base64::engine::general_purpose::STANDARD
                    .decode(a.line)
                    .map_err(|e| IpcError::new(IpcErrorCode::BadRequest, format!("{command}: {e}")))?;
                Self::GhostSave(GhostLap {
                    track_id: a.track_id,
                    class: a.class,
                    course_version: a.course_version,
                    character_id: a.character_id,
                    lap_ms: a.lap_ms,
                    week: a.week,
                    line,
                })
            }
            "ghost_board" => {
                let a: GhostBoardArgs = typed(command, args)?;
                Self::GhostBoard(GhostBoardInput { track_id: a.track_id, class: a.class, course_version: a.course_version, week: a.week, limit: a.limit.min(MAX_LIST_LIMIT) })
            }
            "ghost_get" => Self::GhostGet { ghost_id: typed::<GhostIdArgs>(command, args)?.ghost_id },
            "course_publish" => {
                let a: CoursePublishArgs = typed(command, args)?;
                let course = Course { format: a.format, name: a.name, data: a.data };
                course.validate().map_err(|e| IpcError::new(IpcErrorCode::InvalidInput, e))?;
                Self::CoursePublish(course)
            }
            "course_unlist" => Self::CourseUnlist { course_id: typed::<CourseIdArgs>(command, args)?.course_id },
            "course_list" => {
                let a: CourseListArgs = typed(command, args)?;
                Self::CourseList(CourseListInput { skip: a.skip, limit: a.limit.min(MAX_COURSES_LISTED) })
            }
            "course_get" => Self::CourseGet { course_id: typed::<CourseIdArgs>(command, args)?.course_id },
            "race_start" => Self::RaceStart { lobby_id: typed::<LobbyIdArgs>(command, args)?.lobby_id },
            "race_get" => Self::RaceGet { lobby_id: typed::<LobbyIdArgs>(command, args)?.lobby_id },
            "lobby_leave" => Self::LobbyLeave {
                lobby_id: typed::<LobbyIdArgs>(command, args)?.lobby_id,
            },
            other => {
                // Do not echo arbitrary input back at length.
                let shown: String = other.chars().take(32).collect();
                return Err(IpcError::new(
                    IpcErrorCode::UnknownCommand,
                    format!("unknown command {shown:?}"),
                ));
            }
        })
    }
}

// ------------------------------------------------------------------- frames

#[derive(Debug)]
pub enum FrameError {
    /// Clean end of stream between frames.
    Eof,
    /// A declared length over [`MAX_FRAME_BYTES`]; the stream cannot be resynchronised.
    TooLarge(usize),
    Io(std::io::Error),
}

impl std::fmt::Display for FrameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Eof => write!(f, "end of stream"),
            Self::TooLarge(n) => write!(f, "frame of {n} bytes exceeds {MAX_FRAME_BYTES}"),
            Self::Io(e) => write!(f, "{e}"),
        }
    }
}

/// Reads one frame's bytes. Refuses an oversized length before allocating.
pub async fn read_frame<R: AsyncRead + Unpin>(r: &mut R) -> Result<Vec<u8>, FrameError> {
    let mut len = [0u8; 4];
    match r.read_exact(&mut len).await {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Err(FrameError::Eof),
        Err(e) => return Err(FrameError::Io(e)),
    }
    let len = u32::from_be_bytes(len) as usize;
    if len > MAX_FRAME_BYTES {
        return Err(FrameError::TooLarge(len));
    }
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf).await.map_err(FrameError::Io)?;
    Ok(buf)
}

pub async fn write_frame<W: AsyncWrite + Unpin>(w: &mut W, bytes: &[u8]) -> std::io::Result<()> {
    if bytes.len() > MAX_FRAME_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "outgoing frame too large",
        ));
    }
    w.write_all(&(bytes.len() as u32).to_be_bytes()).await?;
    w.write_all(bytes).await?;
    w.flush().await
}

/// Serializes a message; one that would exceed the frame limit becomes an
/// `internal` error response for the same id (so main is never left waiting).
pub fn encode(msg: &Outgoing) -> Vec<u8> {
    let bytes = serde_json::to_vec(msg).expect("protocol messages serialize");
    if bytes.len() <= MAX_FRAME_BYTES {
        return bytes;
    }
    let id = match msg {
        Outgoing::Response { id, .. } => *id,
        _ => None,
    };
    serde_json::to_vec(&Outgoing::Response {
        id,
        outcome: Outcome::Error(IpcError::new(
            IpcErrorCode::Internal,
            "response exceeds the frame limit",
        )),
    })
    .expect("protocol messages serialize")
}
