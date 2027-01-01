// Game window preload (WP10 E3): `window.kartNet`, the game's only door to
// the network control plane. Twenty-eight controls, a fixed binary-channel opener,
// and one event subscription;
// no Node, filesystem, shell, generic IPC, Holochain token or zome call.
// Arguments are checked again in main (src/main/kartNet/validate.ts).
//
// Errors reject with a plain `{ name: 'KartNetError', code, message }`
// (codes: invalid_input, not_found, agent_mismatch, control_plane,
// not_initialised, bad_request, busy, timeout, sidecar_unavailable, ...).
import { contextBridge, ipcRenderer } from 'electron';

const EVENT_CHANNEL = 'kart-net:lobby-event';
const MAX_LISTENERS = 32;

type Reply = { ok: true; value: unknown } | { ok: false; error: { code: string; message: string } };

const call = async (channel: string, ...args: unknown[]): Promise<unknown> => {
  const r = (await ipcRenderer.invoke(channel, ...args)) as Reply;
  if (r && r.ok === true) return r.value;
  const e = r && r.ok === false ? r.error : { code: 'internal', message: 'no reply' };
  throw { name: 'KartNetError', code: String(e.code), message: String(e.message) };
};

// One IPC listener per page; subscribers live and die with this page.
const listeners = new Set<(event: unknown) => void>();
ipcRenderer.on(EVENT_CHANNEL, (_e, event: unknown) => {
  for (const l of [...listeners]) {
    try {
      l(event);
    } catch {
      /* a subscriber's error is its own */
    }
  }
});

ipcRenderer.on('kart-net:binary-port',(event)=> {
  if (event.ports.length===1) window.postMessage('kart-net:test-channel',window.location.origin,[event.ports[0]]);
});

contextBridge.exposeInMainWorld(
  'kartNet',
  Object.freeze({
    /** -> { agent, game_id, control_plane_ready, realtime_active } */
    netInit: () => call('kart-net:net-init'),
    /** { name, capacity, track_id, class, laps, character_id, invite_code?, relay_urls?, course_id? } -> LobbyState */
    lobbyCreate: (request: unknown) => call('kart-net:lobby-create', request),
    /** limit 1..50 (default 20) -> LobbyListing[] */
    lobbyList: (limit?: number) =>
      limit === undefined ? call('kart-net:lobby-list') : call('kart-net:lobby-list', limit),
    sessionStart: (lobbyId: string) => call('kart-net:session-start',lobbyId),
    sessionStatus: () => call('kart-net:session-status'),
    sessionStop: () => call('kart-net:session-stop'),
    /** E6.4: this race scene is loaded; the host may schedule the shared start. */
    sessionReady: () => call('kart-net:session-ready'),
    sessionStartNow: () => call('kart-net:session-start-now'),
    /** -> { online } other players seen in the last 2-4 minutes (approximate) */
    onlineCount: () => call('kart-net:online-count'),
    /** The name other players see for this one (at most 16 characters; '' removes it). */
    playerNameSet: (name: string) => call('kart-net:player-name-set', name),
    /** agents (at most 64) -> { names: (string | null)[] } in the same order */
    playerNames: (agents: string[]) => call('kart-net:player-names', agents),
    /** The driver other players see in this one's kart (an id of the game's, e.g. 'zippy'). */
    playerDriverSet: (driver: string) => call('kart-net:player-driver-set', driver),
    /** agents (at most 64) -> { drivers: (string | null)[] } in the same order */
    playerDrivers: (agents: string[]) => call('kart-net:player-drivers', agents),
    /**
     * Save this player's result of the online race that just ended; asking again is safe.
     * bestLapMs: integer or null -> { result_id, lobby_id, signed }; `signed`: whether
     * this player also signed the finishing order (null: nothing to sign it with)
     */
    resultSave: (bestLapMs: number | null) => call('kart-net:result-save', bestLapMs),
    /** -> { validators }: other players' computers that have checked a saved result */
    resultChecks: (resultId: string) => call('kart-net:result-checks', resultId),
    /** { track_id, class, limit } -> { laps: LapRecord[] }: each driver's fastest, fastest first */
    lapBoard: (request: unknown) => call('kart-net:lap-board', request),
    /** { player, limit } -> { results: DriverResult[] }: a driver's latest saved results, newest first */
    driverResults: (request: unknown) => call('kart-net:driver-results', request),
    /** lobby ids (at most 10) -> { races: RaceSignatures[] }: finishing orders and who signed them */
    raceSignatures: (lobbyIds: string[]) => call('kart-net:race-signatures', lobbyIds),
    /**
     * Save a lap and the line it was driven on, outside a race:
     * { track_id, class, course_version, character_id, lap_ms, week, line (base64) }
     * -> { saved, ghost_id, lap_ms }; `saved` is false if this player already has one as fast
     */
    ghostSave: (ghost: unknown) => call('kart-net:ghost-save', ghost),
    /** { track_id, class, course_version, week, limit } -> { ghosts: GhostRow[] }: each driver's fastest, fastest first */
    ghostBoard: (request: unknown) => call('kart-net:ghost-board', request),
    /** -> the lap as it was saved, with its line */
    ghostGet: (ghostId: string) => call('kart-net:ghost-get', ghostId),
    /** Share a course: { format, name, data (JSON text) } -> { course_id }. The same course again gives the same id. */
    coursePublish: (course: unknown) => call('kart-net:course-publish', course),
    /** Take this player's own course off the list; who has its id can still get it. */
    courseUnlist: (courseId: string) => call('kart-net:course-unlist', courseId),
    /** { skip, limit (at most 50) } -> { courses: CourseRow[] }: shared courses, newest first */
    courseList: (request: unknown) => call('kart-net:course-list', request),
    /** -> { format, name, data }, always the course the id stands for. The game must still check it. */
    courseGet: (courseId: string) => call('kart-net:course-get', courseId),
    openTestChannel: () => { ipcRenderer.send('kart-net:binary-open'); },
    raceStart: (lobbyId: string) => call('kart-net:race-start', lobbyId),
    raceGet: (lobbyId: string) => call('kart-net:race-get', lobbyId),
    lobbyGet: (lobbyId: string) => call('kart-net:lobby-get', lobbyId),
    /** { lobby_id, character_id, invite_code? } -> LobbyState */
    lobbyJoin: (request: unknown) => call('kart-net:lobby-join', request),
    /** -> { lobby_id, left, state } */
    lobbyLeave: (lobbyId: string) => call('kart-net:lobby-leave', lobbyId),
    /**
     * cb({ kind: 'updated', state } | { kind: 'left', lobby_id }) after this
     * player's own create / join / leave. Returns unsubscribe().
     */
    onLobbyEvent: (cb: (event: unknown) => void) => {
      if (typeof cb !== 'function') throw new TypeError('onLobbyEvent needs a function');
      if (listeners.size >= MAX_LISTENERS) throw new Error(`at most ${MAX_LISTENERS} lobby listeners`);
      listeners.add(cb);
      return () => {
        listeners.delete(cb);
      };
    },
  })
);
