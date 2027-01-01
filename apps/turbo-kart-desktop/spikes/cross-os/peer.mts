// One peer of the cross-OS spike (README.md). No Electron.
//   PEER=linux ROLE=host SEED=<shared> PLAYERS=4 HAPPS=<dir> node --import tsx spikes/cross-os/peer.mts
import { spawn, ChildProcess } from 'node:child_process';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { createInterface } from 'node:readline';
import { AdminWebsocket, encodeHashToBase64 } from '@holochain/client';
import { SidecarHost } from '../../src/main/kartNet/host';
import { provisionSidecar } from '../../src/main/kartNet/provision';

const env = (k: string, d?: string) => process.env[k] ?? d ?? (() => { throw new Error(`${k} is not set`); })();
const PEER = env('PEER'), HOST = env('ROLE', 'guest') === 'host', SEED = env('SEED');
const PLAYERS = Number(env('PLAYERS', '4')), HAPPS = env('HAPPS');
const JOIN_MS = Number(env('JOIN_MS', '600000'));
const BOOTSTRAP = env('BOOTSTRAP', 'https://dev-test-bootstrap2.holochain.org/');
const GAME_RELAY = process.env.GAME_RELAY ?? 'https://dev-test-bootstrap2.holochain.org/';
const LOBBY = `spike-${SEED}`.slice(0, 32);
const CHARACTER = env('CHARACTER', 'rex');
const DRIVE_MS = 20_000, HZ = 30;
const WIN = process.platform === 'win32';
const bins = path.resolve('resources/bins');
const bin = (prefix: string) => path.join(bins, fs.readdirSync(bins).find((f) => f.startsWith(prefix))!);
const root = fs.mkdtempSync(path.join(os.tmpdir(), 'xos-'));
const kids: ChildProcess[] = [];
const report: Record<string, any> = { peer: PEER, platform: process.platform, arch: process.arch, release: os.release(), steps: {} };
const T0 = Date.now();
const log = (...a: unknown[]) => console.log(`[${PEER} +${((Date.now() - T0) / 1000).toFixed(1)}s]`, ...a);
const ok = (step: string, detail: unknown = true) => { report.steps[step] = detail; log('PASS', step, JSON.stringify(detail)); };
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
const errText = (e: any) => e?.message ? `${e.code ?? e.name}: ${e.message}` : String(e);

async function until<T>(what: string, ms: number, f: () => Promise<T | undefined | null | false>, every = 1000): Promise<T> {
  const end = Date.now() + ms;
  let last = 'no result yet';
  for (;;) {
    try { const v = await f(); if (v) return v as T; last = 'no result yet'; } catch (e) { last = errText(e); }
    if (Date.now() > end) throw new Error(`${what}: gave up after ${ms / 1000} s (${last})`);
    await sleep(every);
  }
}
function start(name: string, file: string, args: string[], cwd: string, match: (line: string) => string | undefined, extraEnv = {}): Promise<string> {
  const child = spawn(file, args, { cwd, env: { ...process.env, ...extraEnv } });
  kids.push(child);
  child.stdin.end('spike-passphrase');
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`${name} was not ready in 120 s`)), 120_000);
    child.once('error', reject);
    child.once('exit', (c, s) => { reject(new Error(`${name} exited early (${c ?? s})`)); });
    createInterface({ input: child.stdout }).on('line', (l) => { const m = match(l); if (m !== undefined) { clearTimeout(timer); resolve(m); } });
    createInterface({ input: child.stderr }).on('line', (l) => log(`${name}!`, l.slice(0, 300)));
  });
}
const freePort = () => new Promise<number>((r) => { const s = net.createServer().listen(0, '127.0.0.1', () => { const p = (s.address() as net.AddressInfo).port; s.close(() => r(p)); }); });

/** 42-byte WP3 kart state: version 1, tick, position moving along x. */
function kartState(tick: number): Buffer {
  const b = Buffer.alloc(42);
  b[0] = 1; b.writeUInt32BE(tick, 2);
  b.writeFloatBE(tick / 10, 6); b.writeFloatBE(1, 18);
  b.writeFloatBE((tick % 1000) / 1000, 38);
  return b;
}

let host: SidecarHost | undefined;
async function main() {
  if (process.platform === 'darwin') {
    // The path the desktop app would use for its helper's socket (runtimeDir() in index.ts).
    const p = path.join(os.homedir(), 'Library/Application Support/dev.holochain-moq.turbo-kart/0.5.x/default/run');
    fs.mkdirSync(p, { recursive: true });
    const sock = path.join(fs.mkdtempSync(path.join(p, 'tk-')), 'kart-net.sock');
    const res = await new Promise((r) => { const s = net.createServer(); s.once('error', (e: any) => r(e.code)); s.listen(sock, () => { s.close(); r('works'); }); });
    report.appSocketPath = { bytes: Buffer.byteLength(sock), result: res };
    log('app socket path', report.appSocketPath);
  }

  // Lair and the conductor, as the app starts them.
  const keystore = path.join(root, 'ks'), data = path.join(root, 'data');
  fs.mkdirSync(keystore); fs.mkdirSync(data);
  const init = spawn(bin('lair-keystore'), ['init', '-p'], { cwd: keystore });
  init.stdin.end('spike-passphrase');
  await until('lair init', 60_000, async () => fs.existsSync(path.join(keystore, 'lair-keystore-config.yaml')) && init.exitCode !== null, 200);
  const lairUrl = await start('lair', bin('lair-keystore'), ['server', '-p'], keystore, (l) => l.includes('# lair-keystore connection_url #') ? l.split('#')[2].trim() : undefined);
  ok('lair', lairUrl.split(':')[0]);
  const adminPort = await freePort();
  const config = {
    data_root_path: data, keystore: { type: 'lair_server', connection_url: lairUrl },
    admin_interfaces: [{ driver: { type: 'websocket', port: adminPort, allowed_origins: 'kangaroo' } }],
    network: { request_timeout_s: 60, bootstrap_url: BOOTSTRAP, relay_url: BOOTSTRAP, target_arc_factor: 1, report: 'none',
      advanced: { coreBootstrap: { backoffMaxMs: 10_000 }, ...(BOOTSTRAP.startsWith('http:') ? { irohTransport: { relayAllowPlainText: true } } : {}) } },
    db_sync_level: 'Normal',
  };
  fs.writeFileSync(path.join(root, 'conductor.yaml'), JSON.stringify(config)); // JSON is YAML
  await start('holochain', bin('holochain'), ['-c', path.join(root, 'conductor.yaml'), '-p'], root, (l) => l.includes('Conductor ready.') ? '' : undefined, { RUST_LOG: 'error', NO_COLOR: '1' });
  const admin = await AdminWebsocket.connect({ url: new URL(`ws://127.0.0.1:${adminPort}`), wsClientOptions: { origin: 'kangaroo' } });
  ok('conductor');

  // 1. The published hApps give the published network's DNA hashes here (never enabled).
  const agent = await admin.generateAgentPubKey();
  const APPS = [['gaming_platform', 'gaming_platform.happ', 'gaming_directory'], ['turbo_kart', 'kangaroo.happ', 'turbo_kart']];
  const expected = JSON.parse(fs.readFileSync(path.join(HAPPS, 'expected-dna-hashes.json'), 'utf-8'));
  for (const [id, file, role] of APPS) {
    const info = await admin.installApp({ agent_key: agent, installed_app_id: `check-${id}`, source: { type: 'path', value: path.resolve(HAPPS, file) } });
    const cell: any = info.cell_info[role][0];
    const hash = encodeHashToBase64(cell.value.cell_id[0]);
    if (hash !== expected[role]) throw new Error(`${role}: ${hash}, expected ${expected[role]}`);
    await admin.uninstallApp({ installed_app_id: `check-${id}` });
  }
  ok('same-dna-as-published-0.5.0', expected);

  // 2. The same hApps on a private test network.
  const player = await admin.generateAgentPubKey();
  for (const [id, file] of APPS) {
    await admin.installApp({ agent_key: player, installed_app_id: id, network_seed: SEED, source: { type: 'path', value: path.resolve(HAPPS, file) } });
    await admin.enableApp({ installed_app_id: id });
  }
  const me = encodeHashToBase64(player);
  ok('happs-enabled');

  // 3. The app's own sidecar host, over the real local channel.
  const received: Record<number, { n: number; lastTick: number }> = {};
  let acked = 0, refused = 0, refusal = '';
  host = new SidecarHost({
    binary: bin('kart-net-sidecar'), runtimeDir: path.join(os.tmpdir(), 'tk'), binaryEnabled: true, requestTimeoutMs: 60_000,
    binaryArgs: GAME_RELAY ? ['--relay-url', GAME_RELAY] : undefined,
    provision: (key) => provisionSidecar(admin, key, path.join(root, 'endpoint.key')), log: (l) => { if (!/diag|kart_rx|dropped_to|race_get failed/.test(l)) log(l.slice(0, 600)); },
  });
  host.on('binary', (b: Buffer) => {
    if (b[4] === 2) { if (b[7] === 0) acked++; else { refused++; refusal = b.subarray(56).toString(); } return; }
    if (b[4] === 3 && b[5] === 4) { const r = received[b[6]] ??= { n: 0, lastTick: 0 }; r.n++; r.lastTick = b.readUInt32BE(56 + 2); }
  });
  // A slow machine can still be busy with the new cells (first run on macOS Intel): the app retries too.
  let starts = 0;
  await until('starting the sidecar', 240_000, async () => { starts++; await host!.start(); return true; }, 5000);
  report.sidecarStarts = starts;
  ok('sidecar-control-channel', WIN ? 'named pipe' : 'unix socket');
  const call = (c: any, a: Record<string, unknown> = {}) => host!.request(c, a) as Promise<any>;
  await until('net_init', 180_000, () => call('net_init'), 3000);
  ok('net-init');

  // 4. One lobby, through Holochain.
  let lobby: string;
  if (HOST) {
    const s = await call('lobby_create', { name: LOBBY, capacity: PLAYERS, track_id: 'palm-cove', class: '100cc', laps: 3, character_id: CHARACTER, invite_code: null, relay_urls: [] });
    log('created', JSON.stringify(s).slice(0, 400));
    lobby = s.lobby_id ?? s.id;
  } else {
    lobby = await until('seeing the lobby', JOIN_MS, async () => { const l = (await call('lobby_list', { limit: 20 })) as any[]; const f = l.find((x) => x.name === LOBBY); return f && (f.lobby_id ?? f.id); }, 3000);
    ok('sees-host-lobby', { afterS: Math.round((Date.now() - T0) / 1000) });
    await until('joining', 120_000, () => call('lobby_join', { lobby_id: lobby, character_id: CHARACTER, invite_code: null }), 3000);
    ok('joined-lobby');
  }
  if (HOST) {
    const joinEnd = Date.now() + JOIN_MS;
    for (;;) {
      const s = await call('lobby_get', { lobby_id: lobby }).catch((e) => log('lobby_get', errText(e)));
      const n = s?.members?.length ?? 0;
      if (n >= PLAYERS || (Date.now() > joinEnd && n >= 2)) { ok('lobby-members', n); break; }
      if (Date.now() > joinEnd) throw new Error(`only ${n} in the lobby`);
      log('members', n);
      await sleep(5000);
    }
    await until('race_start', 180_000, () => call('race_start', { lobby_id: lobby }), 5000);
  }
  const race = await until('race locked', JOIN_MS, async () => (await call('race_get', { lobby_id: lobby }))?.race, 2000);
  const inRace = race.setup.participants.length;
  ok('race-locked', { raceId: race.setup.race_id, players: inRace });

  // 5. Direct player-to-player session and kart states.
  // Peers learn of the race minutes apart on a brand-new network, and each side dials for only
  // 42 s, so everyone enters at one agreed time (as players told to press Enter race together).
  const enterAt = race.started_at_ms + Number(env('ENTER_AFTER_MS', '240000'));
  report.lockedAfterS = Math.round((Date.now() - race.started_at_ms) / 1000);
  log('entering in', Math.round((enterAt - Date.now()) / 1000), 's; learned of the race after', report.lockedAfterS, 's');
  await sleep(Math.max(0, enterAt - Date.now()));
  await until('session_start', 120_000, async () => { await call('session_start', { lobby_id: lobby }); return true; }, 3000);
  const st = await until('all players connected', 120_000, async () => { const s = await call('session_status'); return s.state === 'connected' && s; });
  const members = st.members.map((m: any) => m.agent);
  ok('connected-to-everyone', st.peers.map((p: any) => ({ path: p.path, rtt_ms: p.rtt_ms && Math.round(p.rtt_ms) })));
  await call('session_ready');
  const raceId: string = st.race_id;
  const period = 1000 / HZ, t1 = Date.now();
  let sent = 0, skipped = 0;
  while (Date.now() - t1 < DRIVE_MS) {
    const b = Buffer.alloc(56 + 42);
    b.write('TKR2'); b[4] = 1; b[5] = 4;
    b.writeUInt32BE(sent + skipped + 1, 8); b.writeUInt32BE(st.generation, 12); b.write(raceId, 24, 'ascii');
    kartState(sent + 1).copy(b, 56);
    try { host.sendBinary(b); sent++; } catch { skipped++; }
    await sleep(Math.max(1, t1 + (sent + skipped) * period - Date.now()));
  }
  await sleep(3000);
  const end = await call('session_status');
  report.race = {
    sent, skipped, acked, refused, refusal, kart: end.kart, start: end.race,
    received: Object.fromEntries(members.map((a: string, i: number) => [a === me ? 'me' : `player${i}`, received[i] ?? null])),
    paths: end.peers.map((p: any) => ({ path: p.path, rtt_ms: p.rtt_ms, link: p.link })), errors: end.errors,
  };
  log('race', JSON.stringify(report.race));
  for (let i = 0; i < members.length; i++) if (members[i] !== me && (received[i]?.n ?? 0) < sent / 4) throw new Error(`too few kart states from player ${i}: ${received[i]?.n ?? 0}`);
  ok('kart-states-from-everyone');
  await sleep(8000); // let slower peers finish measuring
}

main().then(() => { report.ok = true; }, (e) => { report.ok = false; report.error = errText(e); log('FAIL', report.error, e?.stack ?? ''); }).finally(async () => {
  await host?.stop().catch(() => undefined);
  for (const k of kids.reverse()) k.kill();
  fs.mkdirSync('test-results', { recursive: true });
  fs.writeFileSync(`test-results/cross-os-${PEER}.json`, JSON.stringify(report, null, 2));
  console.log(`REPORT ${JSON.stringify(report)}`);
  process.exit(report.ok ? 0 : 1);
});
