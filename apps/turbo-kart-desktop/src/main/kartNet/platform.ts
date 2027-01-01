// E7.WINDOWS.1: what this platform's desktop can do online. No Electron
// imports (unit-tested in plain Node).

import { CommandName, KartNetError, kartNetError } from './protocol';

/**
 * Whether this platform has the realtime binary channel (inherited fd 3). A
 * desktop without it must not become a lobby member or start a race: an
 * admitted player who can never connect would make everyone else's race fail
 * at setup. Reading lobbies stays available.
 */
export const REALTIME_AVAILABLE = ['linux', 'darwin', 'win32'].includes(process.platform);
const NEEDS_REALTIME = new Set<CommandName>(['lobby_create', 'lobby_join', 'race_start', 'session_start', 'session_ready', 'session_start_now']);
export const NO_REALTIME_MESSAGE =
  'Online races are not available on this operating system: creating or joining lobbies and starting races are switched off and no race will wait for this computer. Single Player works normally';

/** The refusal for a command this build cannot serve, or null (no IPC, sidecar or Holochain involved). */
export function unsupportedCommand(command: CommandName, realtime = REALTIME_AVAILABLE): KartNetError | null {
  return !realtime && NEEDS_REALTIME.has(command) ? kartNetError('unsupported_platform', NO_REALTIME_MESSAGE) : null;
}
