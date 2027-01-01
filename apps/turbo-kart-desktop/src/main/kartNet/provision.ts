// Least-privilege conductor access for the kart-net sidecar, granted by main
// through Kangaroo's admin websocket (the sidecar never sees it):
// - a capability on the turbo_kart cell, ASSIGNED to the sidecar's own signing
//   key, for the eleven lobby, race and result functions kart-net calls;
// - a separate assigned directory grant for publishing presence, two
//   read-only endpoint-binding queries, the online count and player names;
// - when the signed-results app is there, a grant for its two functions;
// - one single-use, 30 s app token per app;
// - dedicated app interfaces, each bound to one app and allowing only the
//   sidecar origin (a browser page cannot use them), attached once and reused.
// No Electron imports.

import crypto from 'crypto';
import {
  AdminWebsocket,
  AppInfo,
  CellId,
  decodeHashFromBase64,
  encodeHashToBase64,
} from '@holochain/client';
import { PROTOCOL_VERSION, SIDECAR_ORIGIN } from './protocol';
import type { Provisioned } from './host';

export const PLATFORM_APP_ID = 'gaming_platform';
export const KART_APP_ID = 'turbo_kart';
export const KART_ROLE = 'turbo_kart';
export const KART_ZOME = 'turbo_kart';
/** The zome functions `KartNet`'s lobby API calls (crates/turbo-kart-client). */
export const KART_LOBBY_FUNCTIONS = [
  'create_lobby',
  'list_open_lobbies',
  'get_lobby',
  'join_lobby',
  'leave_lobby',
  'start_race',
  'get_race',
  'publish_result',
  'get_result_checks',
  'get_lap_board',
  'get_driver_results',
] as const;
export const PLATFORM_FUNCTIONS = ['publish_signed_presence', 'get_recent_endpoint_bindings', 'get_endpoint_binding', 'mark_online', 'count_online', 'set_player_name', 'get_player_names'] as const;
/** Signed finishing orders: a third app, optional (a player without it still races). */
export const RESULTS_APP_ID = 'turbo_kart_results';
export const RESULTS_ROLE = 'race_results';
export const RESULTS_FUNCTIONS = ['sign_race_sheet', 'get_race_signatures'] as const;
export const TOKEN_EXPIRY_SECONDS = 30;
export const CAP_GRANT_TAG = 'turbo-kart-sidecar';

function provisionedCell(app: AppInfo, role: string): CellId {
  const cell = app.cell_info[role]?.find((c) => c.type === 'provisioned');
  if (!cell || cell.type !== 'provisioned') throw new Error(`${app.installed_app_id} has no ${role} cell`);
  return cell.value.cell_id;
}

/** Both apps installed, enabled and under one agent; returns that agent. */
export function checkSameAgent(apps: AppInfo[]): { agent: string; platform: AppInfo; kart: AppInfo } {
  const platform = apps.find((a) => a.installed_app_id === PLATFORM_APP_ID);
  const kart = apps.find((a) => a.installed_app_id === KART_APP_ID);
  if (!platform || !kart) throw new Error('gaming_platform and turbo_kart must both be installed');
  for (const a of [platform, kart]) {
    if (a.status.type !== 'enabled') throw new Error(`${a.installed_app_id} is ${a.status.type}`);
  }
  const agent = encodeHashToBase64(platform.agent_pub_key);
  const cellAgents = [platform, kart]
    .flatMap((a) => Object.values(a.cell_info).flat())
    .flatMap((c) => (c.type === 'provisioned' ? [c.value.cell_id[1]] : []));
  const keys = [kart.agent_pub_key, ...cellAgents];
  if (keys.some((k) => encodeHashToBase64(k) !== agent)) {
    throw new Error('gaming_platform and turbo_kart run under different agents');
  }
  return { agent, platform, kart };
}

/** The signed-results cell, if that app is usable: same agent, enabled. */
export function signedResultsCell(apps: AppInfo[], agent: string): CellId | undefined {
  const app = apps.find((a) => a.installed_app_id === RESULTS_APP_ID);
  if (app?.status.type !== 'enabled') return undefined;
  const cell = app.cell_info[RESULTS_ROLE]?.find((c) => c.type === 'provisioned');
  if (cell?.type !== 'provisioned' || encodeHashToBase64(cell.value.cell_id[1]) !== agent) return undefined;
  return cell.value.cell_id;
}

async function sidecarInterface(admin: AdminWebsocket, appId: string): Promise<number> {
  const existing = (await admin.listAppInterfaces()).find(
    (i) => i.installed_app_id === appId && i.allowed_origins === SIDECAR_ORIGIN
  );
  if (existing) return existing.port;
  const { port } = await admin.attachAppInterface({
    allowed_origins: SIDECAR_ORIGIN,
    installed_app_id: appId,
  });
  return port;
}

export async function provisionSidecar(admin: AdminWebsocket, signingKey: string, endpointKeyPath?: string): Promise<Provisioned> {
  const apps = await admin.listApps({});
  const { agent, kart, platform } = checkSameAgent(apps);
  const resultsCell = signedResultsCell(apps, agent);
  const kartCell = provisionedCell(kart, KART_ROLE);
  const platformCell = provisionedCell(platform, 'gaming_directory');

  const [platformPort, kartPort] = [
    await sidecarInterface(admin, PLATFORM_APP_ID),
    await sidecarInterface(admin, KART_APP_ID),
  ];

  // In parallel: the first grant in a new cell also runs its zomes' init, which can wait up to a
  // minute per cell for peers that have just gone offline (135 s for all three, one by one, on Windows).
  const grantTo = async (cell_id: CellId, zome: string, functions: readonly string[]) => {
    const secret = new Uint8Array(crypto.randomBytes(64));
    const action_hash = await admin.grantZomeCallCapability({ cell_id, cap_grant: {
      tag: CAP_GRANT_TAG,
      functions: { type: 'listed', value: functions.map((f) => [zome, f]) },
      access: { type: 'assigned', value: { secret, assignees: [decodeHashFromBase64(signingKey)] } },
    } });
    return { cell_id, secret, action_hash };
  };
  const grantResults = async (cell: CellId) => {
    const port = await sidecarInterface(admin, RESULTS_APP_ID);
    return { port, ...(await grantTo(cell, 'race_results', RESULTS_FUNCTIONS)) };
  };
  const [kartGrant, platformGrant, resultsGrant] = await Promise.allSettled([
    grantTo(kartCell, KART_ZOME, KART_LOBBY_FUNCTIONS),
    grantTo(platformCell, 'moq_directory', PLATFORM_FUNCTIONS),
    resultsCell ? grantResults(resultsCell) : undefined,
  ]);
  if (resultsGrant.status === 'rejected') {
    const e = resultsGrant.reason;
    console.error(`Signed results are off: ${e instanceof Error ? e.message : e}`);
  }
  const results = resultsGrant.status === 'fulfilled' ? resultsGrant.value : undefined;
  const revoke = async () => {
    const granted = [kartGrant, platformGrant, resultsGrant].flatMap((g) => (g.status === 'fulfilled' && g.value ? [g.value] : []));
    const settled = await Promise.allSettled(granted.map(({ action_hash, cell_id }) => admin.revokeZomeCallCapability({ action_hash, cell_id })));
    for (const r of settled) if (r.status === 'rejected') throw r.reason;
  };
  if (kartGrant.status === 'rejected' || platformGrant.status === 'rejected') {
    await revoke().catch(() => undefined);
    throw kartGrant.status === 'rejected' ? kartGrant.reason : (platformGrant as PromiseRejectedResult).reason;
  }
  const { secret } = kartGrant.value, platformSecret = platformGrant.value.secret;
  try {
    const token = async (installed_app_id: string) =>
      (await admin.issueAppAuthenticationToken({
        installed_app_id,
        single_use: true,
        expiry_seconds: TOKEN_EXPIRY_SECONDS,
      })).token;
    return {
      message: {
        type: 'provision',
        protocol: PROTOCOL_VERSION,
        origin: SIDECAR_ORIGIN,
        endpoint_key_path: endpointKeyPath,
        platform: { app_port: platformPort, token: Array.from(await token(PLATFORM_APP_ID)), cap_secret: Array.from(platformSecret) },
        kart: {
          app_port: kartPort,
          token: Array.from(await token(KART_APP_ID)),
          cap_secret: Array.from(secret),
        },
        ...(results && {
          results: { app_port: results.port, token: Array.from(await token(RESULTS_APP_ID)), cap_secret: Array.from(results.secret) },
        }),
      },
      revoke,
    };
  } catch (e) {
    await revoke().catch(() => undefined);
    throw e;
  }
}
