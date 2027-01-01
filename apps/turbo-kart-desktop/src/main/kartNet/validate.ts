// Argument validation in Electron main for the renderer's kart-net calls.
// Main checks shape and size (closed objects, exact types, byte bounds equal
// to the DNA's own maxima); what a value means (a known character, track,
// class, player count) stays kart-net's and the DNA's to judge, so their
// `invalid_input` codes are unchanged. No Electron imports (unit-tested in Node).

import { CommandName, KartNetError, kartNetError } from './protocol';

// crates/turbo-kart/src/lib.rs
const MAX_LOBBY_NAME_BYTES = 128;
const MAX_TRACK_ID_LEN = 32;
const MAX_CLASS_LEN = 8;
const MAX_CHARACTER_ID_LEN = 16;
const MAX_INVITE_CODE_LEN = 64;
const MAX_LAP_MS = 600_000;
// crates/ghost-lap: MAX_LAP_MS in samples of 9 bytes, as base64
const MAX_GHOST_LAP_MS = 300_000;
const MAX_GHOST_LINE = Math.ceil(((MAX_GHOST_LAP_MS / 100 + 1) * 9) / 3) * 4;
const BASE64 = /^[A-Za-z0-9+/]+={0,2}$/;
// crates/kart-records
const MAX_SIGNATURE_RACES = 10;
const MAX_RELAY_URLS = 4;
const MAX_RELAY_URL_LEN = 256;
// dna/gaming_directory/coordinator/src/lib.rs
const MAX_PLAYER_NAME_BYTES = 64;
const MAX_PLAYER_NAMES = 64;
// crates/player-course, crates/kart-records
const MAX_COURSE_NAME_BYTES = 128;
const MAX_COURSE_BYTES = 16 * 1024;
const MAX_COURSE_SKIP = 100_000;
/** Course ids are base64url entry hashes. */
const COURSE_ID = /^uhCEk[A-Za-z0-9_-]{48}$/;
/** Agent keys are base64url too (53 chars). */
const AGENT = /^uhCAk[A-Za-z0-9_-]{48}$/;
/** Who sits in a player's kart; the game knows which ids exist. */
const DRIVER = /^[a-z0-9_]{1,16}$/;
export const MAX_LIST_LIMIT = 50;
export const DEFAULT_LIST_LIMIT = 20;
/** Lobby ids are base64url action hashes (53 chars); allow some slack, no other characters. */
const LOBBY_ID = /^[A-Za-z0-9_-]{1,64}$/;

export type Validated = { ok: true; args: Record<string, unknown> } | { ok: false; error: KartNetError };

const bad = (message: string): Validated => ({ ok: false, error: kartNetError('bad_request', message) });

function isPlainObject(v: unknown): v is Record<string, unknown> {
  if (typeof v !== 'object' || v === null || Array.isArray(v)) return false;
  const proto = Object.getPrototypeOf(v);
  return proto === Object.prototype || proto === null;
}

function str(v: unknown, field: string, maxBytes: number, minBytes = 1): string | KartNetError {
  if (typeof v !== 'string') return kartNetError('bad_request', `${field} must be a string`);
  const n = Buffer.byteLength(v, 'utf-8');
  if (n < minBytes || n > maxBytes) {
    return kartNetError('bad_request', `${field} must be ${minBytes}..${maxBytes} bytes`);
  }
  return v;
}

function u8(v: unknown, field: string): number | KartNetError {
  if (typeof v !== 'number' || !Number.isInteger(v) || v < 0 || v > 255) {
    return kartNetError('bad_request', `${field} must be an integer 0..255`);
  }
  return v;
}

const isErr = (v: unknown): v is KartNetError =>
  typeof v === 'object' && v !== null && 'code' in v && 'message' in v;

/** Checks `obj` has only `allowed` keys and all of `required`. */
function closed(obj: unknown, what: string, required: string[], optional: string[]): KartNetError | Record<string, unknown> {
  if (!isPlainObject(obj)) return kartNetError('bad_request', `${what} must be an object`);
  const allowed = new Set([...required, ...optional]);
  for (const k of Object.keys(obj)) {
    if (!allowed.has(k)) return kartNetError('bad_request', `${what}: unknown field ${JSON.stringify(k.slice(0, 32))}`);
  }
  for (const k of required) {
    if (!(k in obj)) return kartNetError('bad_request', `${what}: missing ${k}`);
  }
  return obj;
}

const int = (v: unknown, min: number, max: number): v is number => typeof v === 'number' && Number.isInteger(v) && v >= min && v <= max;

/** What names a board of ghost laps: course, class, course version and (or null) challenge week. */
function ghostBoard(o: Record<string, unknown>): KartNetError | { track_id: string; class: string; course_version: number; week: number | null } {
  const track_id = str(o.track_id, 'track_id', MAX_TRACK_ID_LEN);
  const cls = str(o.class, 'class', MAX_CLASS_LEN);
  if (isErr(track_id)) return track_id;
  if (isErr(cls)) return cls;
  if (!int(o.course_version, 0, 0xffff)) return kartNetError('bad_request', 'course_version must be an integer 0..65535');
  if (o.week !== null && !int(o.week, 0, 0xffffffff)) return kartNetError('bad_request', 'week must be null or a week number');
  return { track_id, class: cls, course_version: o.course_version, week: o.week };
}

function lobbyId(v: unknown): string | KartNetError {
  if (typeof v !== 'string' || !LOBBY_ID.test(v)) {
    return kartNetError('bad_request', 'lobby_id must be 1..64 characters of [A-Za-z0-9_-]');
  }
  return v;
}

function inviteCode(v: unknown): string | null | KartNetError {
  if (v === undefined || v === null) return null;
  return str(v, 'invite_code', MAX_INVITE_CODE_LEN);
}

function courseId(v: unknown): string | KartNetError {
  return typeof v === 'string' && COURSE_ID.test(v) ? v : kartNetError('bad_request', 'not a course id');
}

/** Turns the renderer's arguments into the sidecar's `args`, or refuses them. */
export function validate(command: CommandName, input: unknown[]): Validated {
  if (input.length > 1) return bad(`${command} takes at most one argument`);
  const [a] = input;
  switch (command) {
    case 'session_status':
    case 'session_stop':
    case 'session_ready':
    case 'session_start_now':
    case 'online_mark':
    case 'online_count':
    case 'net_init':
      if (a !== undefined) return bad(`${command} takes no arguments`);
      return { ok: true, args: {} };
    case 'result_save': {
      // The rest of the result comes from the sidecar's own view of the race.
      if (a !== null && (typeof a !== 'number' || !Number.isInteger(a) || a < 1 || a > MAX_LAP_MS)) {
        return bad(`best_lap_ms must be null or an integer 1..${MAX_LAP_MS}`);
      }
      return { ok: true, args: { best_lap_ms: a } };
    }
    case 'result_checks': {
      const id = lobbyId(a);
      return isErr(id) ? bad('result_id must be 1..64 characters of [A-Za-z0-9_-]') : { ok: true, args: { result_id: id } };
    }
    case 'lap_board': {
      const o = closed(a, 'request', ['track_id', 'class', 'limit'], []);
      if (isErr(o)) return { ok: false, error: o };
      const track_id = str(o.track_id, 'track_id', MAX_TRACK_ID_LEN);
      const cls = str(o.class, 'class', MAX_CLASS_LEN);
      if (isErr(track_id)) return { ok: false, error: track_id };
      if (isErr(cls)) return { ok: false, error: cls };
      if (typeof o.limit !== 'number' || !Number.isInteger(o.limit) || o.limit < 1 || o.limit > MAX_LIST_LIMIT) {
        return bad(`limit must be an integer 1..${MAX_LIST_LIMIT}`);
      }
      return { ok: true, args: { track_id, class: cls, limit: o.limit } };
    }
    case 'driver_results': {
      const o = closed(a, 'request', ['player', 'limit'], []);
      if (isErr(o)) return { ok: false, error: o };
      const player = lobbyId(o.player);
      if (isErr(player)) return bad('player must be 1..64 characters of [A-Za-z0-9_-]');
      if (typeof o.limit !== 'number' || !Number.isInteger(o.limit) || o.limit < 1 || o.limit > MAX_LIST_LIMIT) {
        return bad(`limit must be an integer 1..${MAX_LIST_LIMIT}`);
      }
      return { ok: true, args: { player, limit: o.limit } };
    }
    case 'race_signatures': {
      if (!Array.isArray(a) || a.length > MAX_SIGNATURE_RACES) return bad(`expected at most ${MAX_SIGNATURE_RACES} lobby ids`);
      const ids = a.map(lobbyId);
      return ids.some(isErr) ? bad('lobby ids must be 1..64 characters of [A-Za-z0-9_-]') : { ok: true, args: { lobbies: ids } };
    }
    case 'ghost_save': {
      const o = closed(a, 'ghost', ['track_id', 'class', 'course_version', 'character_id', 'lap_ms', 'week', 'line'], []);
      if (isErr(o)) return { ok: false, error: o };
      const board = ghostBoard(o);
      if (isErr(board)) return { ok: false, error: board };
      const character_id = str(o.character_id, 'character_id', MAX_CHARACTER_ID_LEN);
      if (isErr(character_id)) return { ok: false, error: character_id };
      if (!int(o.lap_ms, 1, MAX_GHOST_LAP_MS)) return bad(`lap_ms must be an integer 1..${MAX_GHOST_LAP_MS}`);
      const line = str(o.line, 'line', MAX_GHOST_LINE);
      if (isErr(line) || !BASE64.test(line)) return bad(`line must be at most ${MAX_GHOST_LINE} characters of base64`);
      return { ok: true, args: { ...board, character_id, lap_ms: o.lap_ms, line } };
    }
    case 'ghost_board': {
      const o = closed(a, 'request', ['track_id', 'class', 'course_version', 'week', 'limit'], []);
      if (isErr(o)) return { ok: false, error: o };
      const board = ghostBoard(o);
      if (isErr(board)) return { ok: false, error: board };
      if (!int(o.limit, 1, MAX_LIST_LIMIT)) return bad(`limit must be an integer 1..${MAX_LIST_LIMIT}`);
      return { ok: true, args: { ...board, limit: o.limit } };
    }
    case 'ghost_get': {
      const id = lobbyId(a);
      return isErr(id) ? bad('ghost_id must be 1..64 characters of [A-Za-z0-9_-]') : { ok: true, args: { ghost_id: id } };
    }
    case 'course_publish': {
      const o = closed(a, 'course', ['format', 'name', 'data'], []);
      if (isErr(o)) return { ok: false, error: o };
      const name = str(o.name, 'name', MAX_COURSE_NAME_BYTES);
      const data = str(o.data, 'data', MAX_COURSE_BYTES, 2);
      if (isErr(name)) return { ok: false, error: name };
      if (isErr(data)) return { ok: false, error: data };
      if (typeof o.format !== 'number' || !Number.isInteger(o.format) || o.format < 1 || o.format > 65_535) return bad('format must be an integer 1..65535');
      return { ok: true, args: { format: o.format, name, data } };
    }
    case 'course_get':
    case 'course_unlist': {
      const id = courseId(a);
      return isErr(id) ? { ok: false, error: id } : { ok: true, args: { course_id: id } };
    }
    case 'course_list': {
      const o = closed(a, 'request', ['skip', 'limit'], []);
      if (isErr(o)) return { ok: false, error: o };
      const int = (v: unknown, min: number, max: number): v is number => typeof v === 'number' && Number.isInteger(v) && v >= min && v <= max;
      if (!int(o.skip, 0, MAX_COURSE_SKIP) || !int(o.limit, 1, MAX_LIST_LIMIT)) return bad(`limit must be 1..${MAX_LIST_LIMIT} and skip 0..${MAX_COURSE_SKIP}`);
      return { ok: true, args: { skip: o.skip, limit: o.limit } };
    }
    case 'player_name_set': {
      const name = str(a, 'name', MAX_PLAYER_NAME_BYTES, 0);
      return isErr(name) ? { ok: false, error: name } : { ok: true, args: { name } };
    }
    case 'player_driver_set':
      return typeof a === 'string' && DRIVER.test(a) ? { ok: true, args: { driver: a } } : bad('a driver id is 1..16 characters of a-z, 0-9 and _');
    case 'player_drivers':
    case 'player_names': {
      if (!Array.isArray(a) || a.length > MAX_PLAYER_NAMES || !a.every((x) => typeof x === 'string' && AGENT.test(x))) {
        return bad(`agents must be an array of at most ${MAX_PLAYER_NAMES} agent keys`);
      }
      return { ok: true, args: { agents: [...a] } };
    }
    case 'lobby_list': {
      const limit = a === undefined ? DEFAULT_LIST_LIMIT : a;
      if (typeof limit !== 'number' || !Number.isInteger(limit) || limit < 1 || limit > MAX_LIST_LIMIT) {
        return bad(`limit must be an integer 1..${MAX_LIST_LIMIT}`);
      }
      return { ok: true, args: { limit } };
    }
    case 'session_start':
    case 'race_start':
    case 'race_get':
    case 'lobby_get':
    case 'lobby_leave': {
      const id = lobbyId(a);
      return isErr(id) ? { ok: false, error: id } : { ok: true, args: { lobby_id: id } };
    }
    case 'lobby_create': {
      const o = closed(a, 'request', ['name', 'capacity', 'track_id', 'class', 'laps', 'character_id'], ['invite_code', 'relay_urls', 'course_id']);
      if (isErr(o)) return { ok: false, error: o };
      const fields = {
        name: str(o.name, 'name', MAX_LOBBY_NAME_BYTES),
        capacity: u8(o.capacity, 'capacity'),
        track_id: str(o.track_id, 'track_id', MAX_TRACK_ID_LEN),
        class: str(o.class, 'class', MAX_CLASS_LEN),
        laps: u8(o.laps, 'laps'),
        character_id: str(o.character_id, 'character_id', MAX_CHARACTER_ID_LEN),
        invite_code: inviteCode(o.invite_code),
        ...(o.course_id === undefined ? {} : { course_id: courseId(o.course_id) }),
      };
      for (const v of Object.values(fields)) if (isErr(v)) return { ok: false, error: v };
      const relays = o.relay_urls === undefined ? [] : o.relay_urls;
      if (!Array.isArray(relays) || relays.length > MAX_RELAY_URLS) {
        return bad(`relay_urls must be an array of at most ${MAX_RELAY_URLS}`);
      }
      const relay_urls: string[] = [];
      for (const r of relays) {
        const s = str(r, 'relay_urls[]', MAX_RELAY_URL_LEN);
        if (isErr(s)) return { ok: false, error: s };
        relay_urls.push(s);
      }
      return { ok: true, args: { ...fields, relay_urls } };
    }
    case 'lobby_join': {
      const o = closed(a, 'request', ['lobby_id', 'character_id'], ['invite_code']);
      if (isErr(o)) return { ok: false, error: o };
      const fields = {
        lobby_id: lobbyId(o.lobby_id),
        character_id: str(o.character_id, 'character_id', MAX_CHARACTER_ID_LEN),
        invite_code: inviteCode(o.invite_code),
      };
      for (const v of Object.values(fields)) if (isErr(v)) return { ok: false, error: v };
      return { ok: true, args: fields };
    }
  }
}
