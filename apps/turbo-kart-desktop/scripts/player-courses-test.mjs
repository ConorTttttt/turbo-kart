// Can players race their own courses on today's network? Two players, two conductors, real Holochain.
//
// The `turbo_kart` network only accepts its built-in track ids, and changing that list would
// start a new network. So a lobby that races a player's course:
//   - names a built-in track in that network (CARRIER), which every racer's app ignores;
//   - is an invite lobby whose code is derived from the course's fingerprint (courseCode), so
//     an app that does not know player courses cannot join by mistake, and every join proves
//     that the player has the same course as the host;
//   - names the course in the `player_courses` network, which the host's own link says.
//
//   BINS=<dir: holochain, lair-keystore, kitsune2-bootstrap-srv> TURBO_KART_HAPP=<published turbo_kart happ> \
//     COURSES_HAPP=<player_courses.happ> [CLIENT=<@holochain/client package dir>] node scripts/player-courses-test.mjs
import { spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { createInterface } from 'node:readline';
import { pathToFileURL } from 'node:url';

const { AdminWebsocket, AppWebsocket, encodeHashToBase64 } = await import(process.env.CLIENT ? pathToFileURL(path.resolve(process.env.CLIENT, 'lib/index.js')).href : '@holochain/client');
const need = (k) => path.resolve(process.env[k] ?? (() => { throw new Error(`${k} is not set`); })());
const BINS = need('BINS'), KART = need('TURBO_KART_HAPP'), COURSES = need('COURSES_HAPP');
const CARRIER = 'mirror-cove'; // minimum lap 5 s, like every track but Palm Cove
/** The invite code of a lobby that races `course`. `secret` is the players' own code, if any. */
const courseCode = (course, secret = '') => 'tkc1-' + createHash('sha256').update(`tkc1|${course}|${secret}`).digest('base64url');

const root = fs.mkdtempSync(path.join(os.tmpdir(), 'courses-')), kids = [], t0 = Date.now();
const pass = (what, d = '') => console.log(`[+${((Date.now() - t0) / 1000).toFixed(1)}s] PASS ${what}`, d);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function until(what, f, ms = 60_000) {
  for (const end = Date.now() + ms; ;) {
    let last; try { const v = await f(); if (v) return v; } catch (e) { last = e.message; }
    if (Date.now() > end) throw new Error(`${what}: gave up (${last})`);
    await sleep(500);
  }
}
function start(name, args, cwd, match) {
  const child = spawn(path.join(BINS, name), args, { cwd, env: { ...process.env, RUST_LOG: 'error', NO_COLOR: '1' } });
  kids.push(child); child.stdin.end('test');
  return new Promise((resolve, reject) => {
    child.once('error', reject); child.once('exit', (c) => reject(new Error(`${name} exited (${c})`)));
    for (const s of [child.stdout, child.stderr]) createInterface({ input: s }).on('line', (l) => { if (process.env.VERBOSE) console.log(name, l.slice(0, 300)); const m = match(l); if (m !== undefined) resolve(m); });
  });
}
const freePort = () => new Promise((r) => { const s = net.createServer().listen(0, '127.0.0.1', () => { const { port } = s.address(); s.close(() => r(port)); }); });

async function player(name, bootstrap) {
  const dir = path.join(root, name), ks = path.join(dir, 'ks');
  fs.mkdirSync(path.join(dir, 'data'), { recursive: true }); fs.mkdirSync(ks);
  const init = spawn(path.join(BINS, 'lair-keystore'), ['init', '-p'], { cwd: ks }); init.stdin.end('test');
  await new Promise((r) => init.once('exit', r));
  const lair = await start('lair-keystore', ['server', '-p'], ks, (l) => l.includes('connection_url #') ? l.split('#')[2].trim() : undefined);
  const port = await freePort();
  fs.writeFileSync(path.join(dir, 'c.yaml'), JSON.stringify({
    data_root_path: path.join(dir, 'data'), keystore: { type: 'lair_server', connection_url: lair },
    admin_interfaces: [{ driver: { type: 'websocket', port, allowed_origins: 'kangaroo' } }],
    network: { request_timeout_s: 60, bootstrap_url: bootstrap, relay_url: bootstrap, target_arc_factor: 1, report: 'none',
      advanced: { coreBootstrap: { backoffMaxMs: 2000 }, irohTransport: { relayAllowPlainText: true } } },
    db_sync_level: 'Normal',
  }));
  await start('holochain', ['-c', path.join(dir, 'c.yaml'), '-p'], dir, (l) => l.includes('Conductor ready.') ? '' : undefined);
  const origin = { origin: 'kangaroo' }, admin = await AdminWebsocket.connect({ url: new URL(`ws://127.0.0.1:${port}`), wsClientOptions: origin });
  const agent = await admin.generateAgentPubKey(), call = {}, dna = {};
  for (const [id, file] of [['turbo_kart', KART], ['player_courses', COURSES]]) {
    const app = await admin.installApp({ agent_key: agent, installed_app_id: id, source: { type: 'path', value: file } });
    await admin.enableApp({ installed_app_id: id });
    const { cell_id } = app.cell_info[id][0].value;
    dna[id] = encodeHashToBase64(cell_id[0]);
    await admin.authorizeSigningCredentials(cell_id);
    const at = (await admin.attachAppInterface({ allowed_origins: 'kangaroo' })).port;
    const { token } = await admin.issueAppAuthenticationToken({ installed_app_id: id });
    const ws = await AppWebsocket.connect({ url: new URL(`ws://127.0.0.1:${at}`), token, wsClientOptions: origin });
    call[id] = (fn_name, payload) => ws.callZome({ cell_id, zome_name: id, fn_name, payload });
  }
  return { me: encodeHashToBase64(agent), kart: call.turbo_kart, courses: call.player_courses, dna };
}

async function main() {
  const listen = await start('kitsune2-bootstrap-srv', ['--listen', '127.0.0.1:0'], root, (l) => l.match(/#kitsune2_bootstrap_srv#listening#([^#]+)#/)?.[1]);
  const [host, guest] = await Promise.all(['host', 'guest'].map((n) => player(n, `http://${listen}`)));
  const live = JSON.parse(fs.readFileSync(new URL('../expected-dna-hashes.json', import.meta.url)));
  assert.equal(host.dna.turbo_kart, live.turbo_kart);
  pass('this is the live turbo_kart network, unchanged', host.dna.turbo_kart);

  const lobby = { name: 'My course', max_players: 2, track_id: CARRIER, class: '100cc', laps: 3, relay_urls: [], character_id: 'rex', invite_code: null };
  await assert.rejects(host.kart('create_lobby', { ...lobby, track_id: 'my-own-course' }), /unknown track/);
  pass('it refuses a lobby that names a player\'s course directly');

  const data = JSON.stringify({ theme: 'desert', points: Array.from({ length: 64 }, (_, i) => [Math.round(2500 * Math.cos(i / 10.2)), 0, Math.round(1500 * Math.sin(i / 10.2)), 120]) });
  const course = { format: 1, name: 'My course', data };
  const id = await host.courses('publish_course', course);
  // A later kind of course, which these network rules have never heard of.
  const later = await host.courses('publish_course', { format: 2, name: 'From the future', data: '{"loops":3}' });
  await assert.rejects(host.courses('publish_course', { ...course, data: 'x'.repeat(20_000) }), /at most/);
  const t = Date.now();
  assert.deepEqual(await until('guest downloads the course', () => guest.courses('get_course', id)), course);
  assert.ok(await until('guest downloads the later course', () => guest.courses('get_course', later)));
  const listed = await until('guest lists both', async () => { const l = await guest.courses('list_courses', null); return l.length === 2 && l; });
  assert.deepEqual(listed.map(([, by]) => by), [host.me, host.me]);
  pass('another computer lists and downloads new courses, of a known and a later format', { ms: Date.now() - t, bytes: data.length });
  assert.equal(await guest.courses('publish_course', course), id);
  pass('the same course has the same id, whoever publishes it');

  for (const secret of ['', 'friends1']) {
    const l = encodeHashToBase64(await host.kart('create_lobby', { ...lobby, invite_code: courseCode(id, secret) }));
    await host.courses('set_lobby_course', { lobby: l, course: id });
    const seen = await until('guest sees the lobby', async () => (await guest.kart('list_open_lobbies', 20)).find((s) => s.id === l));
    await guest.courses('set_lobby_course', { lobby: l, course: later }); // not the host: must be ignored
    assert.equal(await until('guest sees its course', () => guest.courses('get_lobby_course', { lobby: l, host: seen.lobby.host })), id);
    const join = (invite_code) => guest.kart('join_lobby', { lobby: l, character_id: 'zippy', invite_code });
    await assert.rejects(join(null), /needs an invite code/);
    await assert.rejects(join(secret || CARRIER), /invite/);
    await assert.rejects(join(courseCode(later, secret)), /invite/);
    if (secret) await assert.rejects(join(courseCode(id)), /invite/);
    await join(courseCode(id, secret));
    const members = await until('host sees the guest', async () => { const s = await host.kart('get_lobby', l); return s?.members.length === 2 && s.members; });
    assert.deepEqual(members.map((m) => m.player), [host.me, guest.me]);
    pass(`${secret ? 'private' : 'open'} lobby: an app without the course, or with another one, is refused; with it, joined`);
  }
}
let failed;
try { await main(); } catch (e) { failed = e; console.error('FAIL', e); }
for (const k of kids.reverse()) k.kill();
await sleep(500); fs.rmSync(root, { recursive: true, force: true });
process.exit(failed ? 1 : 0);
