// Saved and signed results on real Holochain: three players, three conductors, the app's own
// sidecar host. Carol has no signed-results app, like a 0.5.0 player.
// No Electron and no internet: Holochain's bootstrap server runs here too.
//
//   BOOTSTRAP_SRV=<kitsune2-bootstrap-srv> HAPPS=<dir> RESULTS_HAPP=<file> [NEW_HAPPS=<dir>] [SIDECAR=<file>] \
//     node --import tsx scripts/records-test.mts
//
// HAPPS holds gaming_platform.happ and kangaroo.happ (the published 0.5.0 package has them).
// RESULTS_HAPP is race_results.happ.
// With NEW_HAPPS (gaming_directory.happ, turbo_kart.happ) each player is first upgraded the
// way the app does it at start, so this also shows an upgraded 0.5.0 player on the old network.
import { spawn, ChildProcess } from 'node:child_process';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { createInterface } from 'node:readline';
import { AdminWebsocket, AppWebsocket, encodeHashToBase64 } from '@holochain/client';
import { SidecarHost } from '../src/main/kartNet/host';
import { provisionSidecar, RESULTS_APP_ID } from '../src/main/kartNet/provision';
import { updateCoordinators } from '../src/main/coordinatorUpdate';

const need = (k: string) => process.env[k] ?? (() => { throw new Error(`${k} is not set`); })();
const HAPPS = path.resolve(need('HAPPS')), NEW = process.env.NEW_HAPPS && path.resolve(process.env.NEW_HAPPS);
const RESULTS = path.resolve(need('RESULTS_HAPP'));
const GAME = path.resolve(process.env.TURBO_KART_GAME_DIR ?? '../../../turbo-kart-rally-main');
const { encodeProgress, standingsOrder, STATE, STATUS, Q } = await import(path.join(GAME, 'src/progress.js'));
const bins = path.resolve('resources/bins');
const bin = (prefix: string) => path.join(bins, fs.readdirSync(bins).find((f) => f.startsWith(prefix))!);
const SIDECAR = path.resolve(process.env.SIDECAR ?? bin('kart-net-sidecar'));
const TRACK = 'mirror-cove'; // minimum lap 5 s
const root = fs.mkdtempSync(path.join(os.tmpdir(), 'rec-'));
const kids: ChildProcess[] = [], hosts: SidecarHost[] = [];
const T0 = Date.now();
const pass = (what: string, detail: unknown = '') => console.log(`[+${((Date.now() - T0) / 1000).toFixed(1)}s] PASS ${what} ${detail ? JSON.stringify(detail) : ''}`);
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
async function until<T>(what: string, ms: number, f: () => Promise<T | undefined | null | false>, every = 500): Promise<T> {
  const end = Date.now() + ms;
  for (let last = 'no result';;) {
    try { const v = await f(); if (v) return v as T; } catch (e: any) { last = `${e.code ?? ''} ${e.message ?? e}`; }
    if (Date.now() > end) throw new Error(`${what}: gave up after ${ms / 1000} s (${last})`);
    await sleep(every);
  }
}
function start(file: string, args: string[], cwd: string, match: (line: string) => string | undefined): Promise<string> {
  const child = spawn(file, args, { cwd, env: { ...process.env, RUST_LOG: process.env.RUST_LOG ?? 'error', NO_COLOR: '1' } });
  kids.push(child);
  child.stdin.end('test');
  return new Promise((resolve, reject) => {
    child.once('error', reject);
    child.once('exit', (c) => reject(new Error(`${path.basename(file)} exited (${c})`)));
    for (const s of [child.stdout, child.stderr]) createInterface({ input: s }).on('line', (l) => { const m = match(l); if (process.env.VERBOSE) console.log(path.basename(file), l.slice(0, 300)); if (m !== undefined) resolve(m); });
  });
}
const freePort = () => new Promise<number>((r) => { const s = net.createServer().listen(0, '127.0.0.1', () => { const p = (s.address() as net.AddressInfo).port; s.close(() => r(p)); }); });

async function player(name: string, bootstrap: string) {
  const dir = path.join(root, name), ks = path.join(dir, 'ks');
  fs.mkdirSync(path.join(dir, 'data'), { recursive: true }); fs.mkdirSync(ks);
  const init = spawn(bin('lair-keystore'), ['init', '-p'], { cwd: ks }); init.stdin.end('test');
  await new Promise((r) => init.once('exit', r));
  const lair = await start(bin('lair-keystore'), ['server', '-p'], ks, (l) => l.includes('connection_url #') ? l.split('#')[2].trim() : undefined);
  const port = await freePort();
  fs.writeFileSync(path.join(dir, 'c.yaml'), JSON.stringify({
    data_root_path: path.join(dir, 'data'), keystore: { type: 'lair_server', connection_url: lair },
    admin_interfaces: [{ driver: { type: 'websocket', port, allowed_origins: 'kangaroo' } }],
    network: { request_timeout_s: 60, bootstrap_url: bootstrap, relay_url: bootstrap, target_arc_factor: 1, report: 'none',
      advanced: { coreBootstrap: { backoffMaxMs: 2000 }, irohTransport: { relayAllowPlainText: true } } },
    db_sync_level: 'Normal',
  }));
  await start(bin('holochain'), ['-c', path.join(dir, 'c.yaml'), '-p'], dir, (l) => l.includes('Conductor ready.') ? '' : undefined);
  const admin = await AdminWebsocket.connect({ url: new URL(`ws://127.0.0.1:${port}`), wsClientOptions: { origin: 'kangaroo' } });
  const agent = await admin.generateAgentPubKey();
  const dna: Record<string, string> = {};
  for (const [id, file, role, fresh] of [['gaming_platform', 'gaming_platform.happ', 'gaming_directory', 'gaming_directory.happ'], ['turbo_kart', 'kangaroo.happ', 'turbo_kart', 'turbo_kart.happ']]) {
    const app = await admin.installApp({ agent_key: agent, installed_app_id: id, source: { type: 'path', value: path.join(HAPPS, file) } });
    await admin.enableApp({ installed_app_id: id });
    if (NEW) assert.deepEqual(await updateCoordinators(admin, app, path.join(NEW, fresh), path.join(dir, 'applied.json')), [role]);
    dna[role] = encodeHashToBase64((app.cell_info[role][0] as any).value.cell_id[0]);
  }
  if (name !== 'carol') {
    await admin.installApp({ agent_key: agent, installed_app_id: RESULTS_APP_ID, source: { type: 'path', value: RESULTS } });
    await admin.enableApp({ installed_app_id: RESULTS_APP_ID });
  }
  const host = new SidecarHost({
    binary: SIDECAR, runtimeDir: path.join(dir, 'run'), binaryEnabled: true, requestTimeoutMs: 60_000, log: (l) => { if (process.env.VERBOSE) console.log(name, l); },
    provision: (key) => provisionSidecar(admin, key, path.join(dir, 'endpoint.key')),
  });
  hosts.push(host);
  host.on('binary', () => undefined);
  await until(`${name} sidecar`, 60_000, async () => { await host.start(); return true; });
  const call = (c: any, a: Record<string, unknown> = {}) => host.request(c, a) as Promise<any>;
  await until(`${name} net_init`, 60_000, () => call('net_init'));
  return { name, host, call, admin, me: encodeHashToBase64(agent), dna };
}

async function main() {
  const listen = await start(path.resolve(need('BOOTSTRAP_SRV')), ['--listen', '127.0.0.1:0'], root, (l) => l.match(/#kitsune2_bootstrap_srv#listening#([^#]+)#/)?.[1]);
  const [a, b, c] = await Promise.all(['alice', 'bob', 'carol'].map((n) => player(n, `http://${listen}`)));
  const expected = path.join(HAPPS, 'expected-dna-hashes.json');
  if (fs.existsSync(expected)) assert.deepEqual(a.dna, JSON.parse(fs.readFileSync(expected, 'utf-8')));
  assert.deepEqual(a.dna, b.dna); assert.deepEqual(a.dna, c.dna);
  pass('all players are on the same network', a.dna);

  // Who sits in each kart travels like the players' names; carol has chosen nobody.
  await Promise.all([a.call('player_driver_set', { driver: 'art' }), b.call('player_driver_set', { driver: 'zippy' }), b.call('player_name_set', { name: 'Bob' })]);
  await a.call('player_driver_set', { driver: 'paul' });
  await assert.rejects(a.call('player_driver_set', { driver: 'Not an id' }));
  for (const p of [a, b, c]) {
    await until(`${p.name} sees the drivers`, 90_000, async () => JSON.stringify((await p.call('player_drivers', { agents: [a.me, b.me, c.me] })).drivers) === '["paul","zippy",null]');
    await until(`${p.name} sees bob's name`, 60_000, async () => JSON.stringify((await p.call('player_names', { agents: [b.me, a.me] })).names) === '["Bob",null]');
  }
  pass('everyone sees who drives each kart, the latest choice, and the names beside it');

  const lobby = (await a.call('lobby_create', { name: 'Records', capacity: 3, track_id: TRACK, class: '100cc', laps: 1, character_id: 'rex', invite_code: null, relay_urls: [] })).lobby_id;
  await until('bob joins', 90_000, () => b.call('lobby_join', { lobby_id: lobby, character_id: 'zippy', invite_code: null }), 1000);
  await until('carol joins', 90_000, () => c.call('lobby_join', { lobby_id: lobby, character_id: 'rex', invite_code: null }), 1000);
  await until('alice sees both', 60_000, async () => (await a.call('lobby_get', { lobby_id: lobby })).members.length === 3);
  await until('race start', 60_000, () => a.call('race_start', { lobby_id: lobby }), 1000);
  for (const p of [b, c]) await until(`${p.name} sees the race`, 60_000, async () => (await p.call('race_get', { lobby_id: lobby })).race);
  await Promise.all([a, b, c].map((p) => until(`${p.name} enters`, 30_000, () => p.call('session_start', { lobby_id: lobby }), 1000)));
  const st = await until('connected', 40_000, async () => { const s = await a.call('session_status'); return s.state === 'connected' && s; });
  await Promise.all([a, b, c].map((p) => p.call('session_ready')));
  await until('GO', 60_000, async () => { const t = (await a.call('session_status')).race.start_in_ms; return t != null && t < 0; }, 100);
  const go = Date.now();
  pass('all players are racing');

  const members: string[] = st.members.map((m: any) => m.agent), ia = members.indexOf(a.me), ib = members.indexOf(b.me), ic = members.indexOf(c.me);
  let seq = 0;
  const progress = (status: number, raceMs: number, set: Record<number, object>) => {
    const racers = Array.from({ length: 8 }, (_, i) => ({ index: i, kind: i < 3 ? 0 : 1, laps: 0, checkpoint: 0, place: 0, state: STATE.RACING, progress: 60_000 - i * 1000, lapMs: 0, finishMs: 0, ...(i in set ? set[i] : status === STATUS.COMPLETED ? { state: STATE.DNF } : {}) }));
    standingsOrder(racers).forEach((i: number, p: number) => { racers[i].place = p + 1; });
    const f = Buffer.alloc(56);
    f.write('TKR2'); f[4] = 1; f[5] = 6; f.writeUInt32BE(++seq, 8); f.writeUInt32BE(st.generation, 12); f.write(st.race_id, 24, 'ascii');
    a.host.sendBinary(Buffer.concat([f, encodeProgress({ status, laps: 1, seq, raceMs, racers })]));
  };
  progress(STATUS.RUNNING, 100, {});
  await sleep(300);
  await assert.rejects(a.call('result_save', { best_lap_ms: null }), { code: 'race_not_ready' });
  pass('nothing is saved while racing');

  await sleep(Math.max(0, 6500 - (Date.now() - go)));
  const fin = (ms: number) => ({ laps: 1, state: STATE.FINISHED, progress: 2 * Q, lapMs: ms, finishMs: ms });
  progress(STATUS.COMPLETED, 6400, { [ia]: fin(6200), [ib]: fin(5900), [ic]: fin(6300) });
  await until('completed', 5000, async () => (await a.call('session_status')).race.progress?.status === STATUS.COMPLETED);
  await assert.rejects(a.call('result_save', { best_lap_ms: 5100_0 }), { code: 'invalid_input' });
  const { result_id: saved, signed, lobby_id } = await a.call('result_save', { best_lap_ms: 6200 });
  assert.deepEqual([signed, lobby_id], [true, lobby]);
  assert.equal((await a.call('result_save', { best_lap_ms: 6200 })).result_id, saved);
  pass('alice saves her result once, from the results screen', saved);

  await until('bob completed', 5000, async () => (await b.call('session_status')).race.progress?.status === STATUS.COMPLETED);
  await b.call('session_stop');
  assert.equal((await b.call('result_save', { best_lap_ms: 5900 })).signed, true);
  pass('bob saves his after leaving the race');

  await until('carol completed', 5000, async () => (await c.call('session_status')).race.progress?.status === STATUS.COMPLETED);
  assert.equal((await c.call('result_save', { best_lap_ms: null })).signed, null);
  assert.deepEqual((await c.call('race_signatures', { lobbies: [lobby] })).races, []);
  pass('carol, without the signed-results app, races and saves as before');

  // Beside the still open session, as the results screen does.
  const t = Date.now();
  const checks = await until('a check from another computer', 60_000, async () => { const c = await a.call('result_checks', { result_id: saved }); return c.validators > 0 && c; });
  assert.ok(checks.validators <= 2);
  pass('another computer checked alice\'s result', { afterMs: Date.now() - t });

  for (const p of [a, b]) {
    const races = await until(`${p.name} sees both signatures`, 60_000, async () => { const r = await p.call('race_signatures', { lobbies: [lobby] }); return r.races[0]?.sheets[0]?.signed_by.length === 2 && r.races; });
    assert.equal(races.length, 1); assert.equal(races[0].sheets.length, 1);
    const { sheet, signed_by } = races[0].sheets[0];
    assert.deepEqual([...signed_by].sort(), [a.me, b.me].sort());
    assert.deepEqual(sheet, { lobby, race_id: st.race_id, track_id: TRACK, class: '100cc', laps: 1, rows: [
      { place: 1, player: b.me, character_id: 'zippy', finish_ms: 5900 }, { place: 2, player: a.me, character_id: 'rex', finish_ms: 6200 }, { place: 3, player: c.me, character_id: 'rex', finish_ms: 6300 }] });
  }
  pass('both read one finishing order, signed by two of the three players', { afterMs: Date.now() - t });

  // Straight to the zome, past the sidecar's checks: the network's own rules refuse a forgery.
  {
    const { port } = await a.admin.attachAppInterface({ allowed_origins: 'forge' });
    const { token } = await a.admin.issueAppAuthenticationToken({ installed_app_id: RESULTS_APP_ID });
    const ws = await AppWebsocket.connect({ url: new URL(`ws://127.0.0.1:${port}`), token, wsClientOptions: { origin: 'forge' } });
    await a.admin.authorizeSigningCredentials((ws.cachedAppInfo!.cell_info.race_results[0] as any).value.cell_id);
    const sign = (sheet: unknown) => ws.callZome({ role_name: 'race_results', zome_name: 'race_results', fn_name: 'sign_race_sheet', payload: sheet });
    const other = { lobby: saved, race_id: 'x', track_id: TRACK, class: '100cc', laps: 1 };
    const row = (place: number, player: string) => ({ place, player, character_id: 'rex', finish_ms: 6000 });
    await assert.rejects(sign({ ...other, rows: [row(1, b.me), row(2, c.me)] }), /did not race/);
    await assert.rejects(sign({ ...other, rows: [row(2, a.me), row(1, b.me)] }), /order of place/);
  }
  pass('a player who was not in a race cannot sign it');

  await a.call('session_stop');
  for (const p of [a, b]) {
    const laps = await until(`${p.name} board`, 60_000, async () => { const r = await p.call('lap_board', { track_id: TRACK, class: '100cc', limit: 20 }); return r.laps.length === 2 && r.laps; }); // carol saved no best lap
    assert.deepEqual(laps.map((l: any) => [l.player, l.lap_ms, l.character_id]), [[b.me, 5900, 'zippy'], [a.me, 6200, 'rex']]);
    assert.deepEqual((await p.call('lap_board', { track_id: TRACK, class: '50cc', limit: 20 })).laps, []);
  }
  pass('both players read the same lap board, fastest first, per class');

  for (const p of [a, b]) for (const [who, place, ms, character] of [[a, 2, 6200, 'rex'], [b, 1, 5900, 'zippy']] as const) {
    const { results } = await p.call('driver_results', { player: who.me, limit: 50 });
    assert.equal(results.length, 1);
    const { result_id, at_ms, ...r } = results[0];
    r.rivals.sort();
    assert.ok(result_id && at_ms > 0);
    assert.deepEqual(r, { race_id: st.race_id, track_id: TRACK, class: '100cc', laps: 1, character_id: character, place, finish_ms: ms, best_lap_ms: ms, rivals: members.filter((m) => m !== who.me).sort(), lobby });
  }
  await assert.rejects(a.call('driver_results', { player: 'nobody', limit: 5 }));
  pass('each player reads the other\'s race history');
}
let failed: unknown;
try { await main(); } catch (e) { failed = e; console.error('FAIL', e); }
await Promise.all(hosts.map((h) => h.stop().catch(() => undefined)));
for (const k of kids.reverse()) k.kill();
await sleep(500);
fs.rmSync(root, { recursive: true, force: true });
process.exit(failed ? 1 : 0);
