// The host leaves an online race: three game windows (PLAYERS=2: two) (headless Chromium, the real game source),
// each with its own race networking process (sidecar/examples/race_node.rs: real iroh endpoints,
// the sidecar's own session code). No Holochain and no Electron, so the lobby is skipped and the
// admission is made up here. Karts are driven by the game's own driver through normal physics.
//
//   cargo build -p turbo-kart-sidecar --example race_node
//   TURBO_KART_THREE=<three@0.170.0 package> node scripts/host-leaves-test.mjs [race|cup] [leave|crash]
//
// Needs `playwright`. Screenshots and results: test-results/host-leaves/<scenario>/.
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { createRequire } from 'node:module';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const { chromium } = createRequire(import.meta.url)('playwright');
const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, '../../..');
const [what = 'race', how = 'leave'] = process.argv.slice(2);
const cup = what === 'cup';
const game = path.resolve(process.env.TURBO_KART_GAME_DIR || path.join(root, '../turbo-kart-rally-main'));
const three = path.resolve(process.env.TURBO_KART_THREE || path.join(here, '../resources/ui/vendor/three@0.170.0'));
const out = path.resolve(process.env.OUT_DIR || path.join(here, '../test-results/host-leaves'), `${what}-${how}${process.env.PLAYERS || ''}`);
fs.mkdirSync(out, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const t0 = Date.now();
const log = (...a) => console.log(`${((Date.now() - t0) / 1000).toFixed(1).padStart(6)}s`, ...a);
const until = async (label, read, ok, ms) => { const end = Date.now() + ms; for (;;) { const v = await read(); if (ok(v)) return v; if (Date.now() > end) throw new Error(`${label}: ${JSON.stringify(v)?.slice(0, 1500)}`); await sleep(200); } };

// ------------------------------------------------------------------ one networking process per player
class Node_ {
  constructor(n) {
    this.child = spawn(path.join(root, 'target/debug/examples/race_node'), [String(n)], { stdio: ['pipe', 'pipe', 'pipe'] });
    this.child.stderr.pipe(fs.createWriteStream(path.join(out, `node-${n}.log`)));
    this.child.stdin.on('error', () => {});
    this.waiting = new Map(); this.id = 0; this.onPacket = null;
    this.me = new Promise((r) => { this.waiting.set(undefined, r); });
    let buf = Buffer.alloc(0);
    this.child.stdout.on('data', (c) => {
      buf = Buffer.concat([buf, c]);
      while (buf.length >= 4 && buf.length >= 4 + buf.readUInt32BE(0)) {
        const end = 4 + buf.readUInt32BE(0), body = buf.subarray(5, end);
        if (buf[4] === 98) this.onPacket?.(body); else { const v = JSON.parse(body); this.waiting.get(v.id)?.(v); this.waiting.delete(v.id); }
        buf = buf.subarray(end);
      }
    });
  }
  send(kind, body) { const h = Buffer.alloc(5); h.writeUInt32BE(body.length + 1); h[4] = kind.charCodeAt(0); this.child.stdin.write(Buffer.concat([h, body])); }
  async call(cmd, more = {}) { const id = ++this.id; const p = new Promise((r) => this.waiting.set(id, r)); this.send('j', Buffer.from(JSON.stringify({ id, cmd, ...more }))); return (await p).status; }
}

// ------------------------------------------------------------------ game files and a WebSocket per window
const PLAYERS = Number(process.env.PLAYERS || 3);
const nodes = [1, 2, 3].slice(0, PLAYERS).map((n) => new Node_(n));
const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.json': 'application/json', '.svg': 'image/svg+xml', '.glb': 'model/gltf-binary' };
const server = http.createServer((req, res) => {
  const url = decodeURIComponent(new URL(req.url, 'http://x').pathname);
  const [base, rel] = url.startsWith('/three/') ? [three, url.slice(7)] : [game, url === '/' ? 'index.html' : url.slice(1)];
  const file = path.join(base, rel);
  if (!file.startsWith(base) || !fs.existsSync(file) || !fs.statSync(file).isFile()) { res.writeHead(404).end(); return; }
  let body = fs.readFileSync(file);
  if (rel === 'index.html') body = String(body).replaceAll('https://cdn.jsdelivr.net/npm/three@0.170.0/', '/three/');
  res.writeHead(200, { 'content-type': TYPES[path.extname(file)] || 'application/octet-stream' }).end(body);
});
/** Just enough WebSocket: unfragmented messages up to 64 KiB. */
server.on('upgrade', (req, socket) => {
  const node = nodes[Number(req.url.slice(1))];
  socket.write(`HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${crypto.createHash('sha1').update(req.headers['sec-websocket-key'] + '258EAFA5-E914-47DA-95CA-C5AB0DC85B11').digest('base64')}\r\n\r\n`);
  const write = (op, body) => { const h = body.length < 126 ? Buffer.from([0x80 | op, body.length]) : Buffer.from([0x80 | op, 126, body.length >> 8, body.length & 255]); socket.write(Buffer.concat([h, body])); };
  socket.on('error', () => {});
  node.onPacket = (b) => write(2, b);
  let buf = Buffer.alloc(0);
  socket.on('data', (c) => {
    buf = Buffer.concat([buf, c]);
    for (;;) {
      if (buf.length < 2) return;
      let len = buf[1] & 127, o = 2;
      if (len === 126) { if (buf.length < 4) return; len = buf.readUInt16BE(2); o = 4; }
      if (buf.length < o + 4 + len) return;
      const op = buf[0] & 15, mask = buf.subarray(o, o + 4), body = Buffer.from(buf.subarray(o + 4, o + 4 + len)).map((x, i) => x ^ mask[i & 3]);
      buf = buf.subarray(o + 4 + len);
      if (op === 2) node.send('b', body);
      else if (op === 1) { const { id, cmd } = JSON.parse(body); node.call(cmd).then((status) => write(1, Buffer.from(JSON.stringify({ id, status })))); }
    }
  });
});
await new Promise((r) => server.listen(0, '127.0.0.1', r));
const origin = `http://127.0.0.1:${server.address().port}`;

/** In the page: what the desktop's preload offers the game, as far as a race needs it. */
function preload(i) {
  const ws = new WebSocket(`${location.origin.replace('http', 'ws')}/${i}`);
  ws.binaryType = 'arraybuffer';
  const open = new Promise((r) => { ws.onopen = r; }), waiting = new Map();
  let id = 0, port = null;
  ws.onmessage = (e) => { if (typeof e.data === 'string') { const v = JSON.parse(e.data); waiting.get(v.id)(v.status); waiting.delete(v.id); } else port?.postMessage(e.data); };
  const call = async (cmd) => { await open; const n = ++id; return new Promise((r) => { waiting.set(n, r); ws.send(JSON.stringify({ id: n, cmd })); }); };
  window.__net = {
    sessionStatus: () => call('status'), sessionReady: () => call('ready'), sessionStop: () => call('stop'),
    openTestChannel() { const c = new MessageChannel(); port = c.port1; port.onmessage = (e) => { if (ws.readyState === 1) ws.send(e.data); }; window.postMessage('kart-net:test-channel', location.origin, [c.port2]); },
  };
}

const results = { scenario: `${what}-${how}` };
let browser;
try {
  const members = await Promise.all(nodes.map((n) => n.me));
  members.forEach((m, i) => { m.character_id = ['rex', 'zippy', 'bella'][i]; m.name = ['Ana', 'Ben', 'Cleo'][i]; });
  const order = members.map((_, i) => i).sort((a, b) => (members[a].agent < members[b].agent ? -1 : 1));
  const host = order[1]; // not the first in line, so the next host is a real choice
  const plan = { race_id: crypto.randomBytes(16).toString('hex'), host: members[host].agent, track_id: cup ? 'adventure-cup' : (process.env.TRACK || 'palm-cove'), laps: Number(process.env.LAPS || 1), members: order.map((i) => members[i]) };
  await Promise.all(nodes.map((n) => n.call('start', plan)));
  await until('sessions', () => Promise.all(nodes.map((n) => n.call('status'))), (v) => v.every((s) => s.state === 'connected'), 30_000);
  log(`${PLAYERS} players connected;`, members[host].name, 'is the host');

  browser = await chromium.launch({ args: ['--use-gl=angle', '--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--disable-background-timer-throttling', '--disable-renderer-backgrounding'] });
  const pages = await Promise.all(nodes.map(async (_, i) => {
    const page = await (await browser.newContext({ viewport: { width: 480, height: 270 } })).newPage();
    page.errors = [];
    page.on('pageerror', (e) => page.errors.push(String(e)));
    page.on('console', (m) => { if (m.type() === 'error' || /tk-diag\] host/.test(m.text())) { log(members[i].name, 'console:', m.text().slice(0, 300)); if (m.type() === 'error' && !/404/.test(m.text())) page.errors.push(m.text()); } });
    await page.addInitScript(preload, i);
    await page.addInitScript(() => localStorage.setItem('tkr-quality', 'low'));
    await page.goto(origin);
    await page.waitForFunction(() => window.__game?.state === 'title', null, { timeout: 90_000 });
    return page;
  }));
  log('game windows open');
  const names = Object.fromEntries(members.map((m) => [m.agent, m.name]));
  await Promise.all(pages.map((p) => p.evaluate(async ({ names, config, participants }) => {
    const port = await new Promise((r) => { addEventListener('message', (e) => { if (e.data === 'kart-net:test-channel') r(e.ports[0]); }, { once: true }); window.__net.openTestChannel(); });
    window.__game.debug.autopilot = true;
    window.__game.menu.h.onNetRace({ port, names, status: await window.__net.sessionStatus(), record: { setup: { config, participants } }, api: window.__net, lobbyId: 'test-lobby', leave: () => window.__net.sessionStop() });
  }, { names, config: { track_id: plan.track_id, laps: plan.laps, class: '100cc', host: plan.host }, participants: [] })));

  const view = (p) => p.evaluate(() => {
    const n = window.__game.net, w = window.__game.world; if (!n) return { state: window.__game.state };
    const b = n.progress.body;
    return { state: window.__game.state, phase: n.phase, reason: n.reason, go: n.goWallMs != null, isHost: n.isHost, hostIndex: n.hostIndex, epoch: n.epoch, local: n.localIndex, round: w.cupRound ?? null, ais: n.aiDrivers, ended: n.progress.ended,
      seq: b?.seq, status: n.progress.status, raceMs: b?.raceMs, racers: b?.racers.map((r) => ({ laps: r.laps, state: r.state, progress: r.progress / 65536, place: r.place, finishMs: r.finishMs })), items: n.items?.enabled, sent: n.items?.stats.sent,
      results: n.progress.results, cup: window.__game.championship?.standings().map((r) => [r.name, r.points]), courses: window.__game.championship?.rounds.length,
      karts: n.karts.map((k) => [k.pos[0], k.pos[2]]), toast: document.querySelector('.hud-toast, .toast')?.textContent, line: document.querySelector('.net-status')?.textContent, results_shown: !!document.querySelector('.res-panel') };
  });
  const all = (ps) => Promise.all(ps.map(view));
  const shot = (p, name) => p.screenshot({ path: path.join(out, `${name}.png`) }).catch(() => {});
  await until('GO', () => all(pages), (v) => v.every((x) => x.go), 180_000);
  log('GO');

  const rest = order.filter((i) => i !== host), stay = rest.map((i) => pages[i]);
  const finished = async (ps, label, ms = 300_000) => until(label, () => all(ps), (v) => v.every((x) => x.ended), ms);
  const mid = async (ps) => until('mid-course', () => all(ps), (v) => v.every((x) => x.racers?.some((r) => r.progress > 1.35)), 240_000);

  const handOver = async (epoch) => {
    const before = await all(stay);
    const at = Date.now();
    if (how === 'crash') { nodes[host].child.kill('SIGKILL'); } else { pages[host].evaluate(() => { window.__game.goToTitle(); }); }
    log(members[host].name, how === 'crash' ? "'s networking is killed" : 'leaves', `at race time ${before[0].raceMs} ms`);
    const v = await until('takeover', () => all(stay), (x) => x.every((y) => y.epoch === epoch && !y.reason) && x.filter((y) => y.isHost).length === 1, 20_000);
    results.takeoverMs = Date.now() - at;
    const next = v.findIndex((x) => x.isHost);
    log(members[rest[next]].name, `is the new host after ${results.takeoverMs} ms; computer racers here: ${v.map((x) => x.ais).join('/')}`);
    assert.deepEqual(v.map((x) => x.ais), v.map((_, i) => (i === next ? 8 - PLAYERS : 0)));
    assert.equal(rest[next], rest[0], 'the first in line');
    return { before, next };
  };
  const goesOn = async ({ before, next }) => {
    await sleep(1500);
    await Promise.all(stay.map((p, i) => shot(p, `after-${i === next ? 'new-host' : 'other'}`)));
    const a = await all(stay); await sleep(4000); const b = await all(stay);
    for (const [i, v] of b.entries()) {
      assert.ok(v.seq > a[i].seq, 'snapshots go on'); assert.equal(v.items, true);
      // Every computer racer moves on both screens, and none lost ground or a lap in the change.
      for (let k = PLAYERS; k < 8; k++) {
        if (v.racers[k].state === 0 && a[i].racers[k].state === 0) assert.ok(v.racers[k].progress > a[i].racers[k].progress, `racer ${k} moves (window ${i}): ${a[i].racers[k].progress} -> ${v.racers[k].progress}`);
        assert.ok(v.racers[k].progress > before[i].racers[k].progress, `racer ${k} kept its progress`);
      }
    }
    log('racing on: computer racers, standings and items all run');
  };
  const same = (v) => { const key = (x) => JSON.stringify(x.results.map((r) => [r.place, r.index, r.time, r.state])); for (const x of v) assert.equal(key(x), key(v[0])); return v[0].results; };

  if (!cup) {
    await mid(stay);
    await goesOn(await handOver(2));
    const v = await finished(stay, 'finish');
    results.finish = same(v).map((r) => `${r.place}. ${r.name} ${r.time ?? r.state}`);
    log('every window shows the same results:', results.finish.join(', '));
    assert.equal(v[0].results.filter((r) => r.state === 'finished').length, 7);
  } else {
    await finished(pages, 'course 1');
    log('course 1 finished');
    const next = (ps) => Promise.all(ps.map(async (p) => { await p.waitForSelector('.res-buttons [data-act=restart]'); await p.click('.res-buttons [data-act=restart]'); }));
    await next(pages);
    await until('course 2', () => all(pages), (v) => v.every((x) => x.round === 1 && x.go), 120_000);
    await mid(stay);
    await goesOn(await handOver(2));
    await finished(stay, 'course 2');
    log('course 2 finished under the new host');
    await sleep(1000); await shot(stay[0], 'standings-after-course-2');
    await next(stay);
    await until('course 3', () => all(stay), (v) => v.every((x) => x.round === 2 && x.go), 120_000);
    log('course 3 started');
    const v = await finished(stay, 'course 3');
    await sleep(1000); await shot(stay[0], 'cup-final');
    for (const x of v) { assert.equal(x.courses, 3); assert.deepEqual(x.cup, v[0].cup); }
    results.cup = v[0].cup;
    log('final standings agree:', JSON.stringify(results.cup));
  }
  for (const [i, p] of stay.entries()) assert.deepEqual(p.errors, [], `window ${i} had no errors`);
  results.ok = true;
  log('PASS');
} catch (e) { results.error = String(e.stack || e); console.error(e); process.exitCode = 1; }
finally {
  fs.writeFileSync(path.join(out, 'results.json'), JSON.stringify(results, null, 2));
  await browser?.close(); for (const n of nodes) n.child.kill(); server.close(); server.closeAllConnections();
}
