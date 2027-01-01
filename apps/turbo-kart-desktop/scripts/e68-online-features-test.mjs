// E6.8: what a player meets in an ordinary online race, in two real desktops (own agents,
// conductors, Lair keystores, sidecars, iroh endpoints, renderers; the current game source).
// Nobody presses Enter race: names, automatic entry, a course with obstacles, three laps
// driven by the game's AIDriver (debug autopilot) through normal physics, results saved on
// Holochain, checked by the other computer and signed by both, Lap Records, and Race again
// followed by a second race.
//
//   E4_CONVERGENCE_MS=180000 sh scripts/with-clean-env.sh node scripts/e68-online-features-test.mjs
//   E68_TRACK=vine-temple  E68_LAPS=3  E68_QUALITY=lowest (a slow computer)
// Evidence: test-results/e68/<run>/; profiles: .test-data/<run id>/ (scripts/test-run.mjs).
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { spawn } from 'node:child_process';
import getPort from 'get-port';
import { Desktop, until, bounded, elapsedWaits, alive, killGroup } from './e4-desktop.mjs';
import { createRun } from './test-run.mjs';
import { freshDir } from './evidence.mjs';

const runCtx = createRun('e68', { desktops: 2 });
const run = runCtx.id.split('-').pop();
const output = path.resolve('test-results/e68', run);
freshDir(output);
const TRACK = process.env.E68_TRACK || 'vine-temple', LAPS = Number(process.env.E68_LAPS || 3);
const expected = JSON.parse(fs.readFileSync('expected-dna-hashes.json'));
const results = [], desktops = [];
let service, log;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const save = (file, value) => fs.writeFileSync(path.join(output, file), JSON.stringify(value, null, 2));
const T0 = Date.now();
function check(id, ok, detail = '') { results.push({ id, ok: !!ok, detail }); console.log(`[+${((Date.now() - T0) / 1000).toFixed(0)}s] ${ok ? 'PASS' : 'FAIL'} ${id} ${detail}`); assert.ok(ok, `${id} ${detail}`); }
const W = "E.BrowserWindow.getAllWindows().find(w => w.webContents.getURL().startsWith('webhapp://webhappwindow'))";
const click = (d, sel) => d.page(`(() => { const n = document.querySelector(${JSON.stringify(sel)}); if (!n || n.disabled) throw new Error('missing/disabled ${sel}'); n.click(); return true; })()`);
const tryClick = (d, sel) => d.page(`(() => { const n = document.querySelector(${JSON.stringify(sel)}); if (!n || n.disabled) return false; n.click(); return true; })()`);
const mp = '.multiplayer-screen.active';
const text = (d, sel = mp) => d.page(`document.querySelector(${JSON.stringify(sel)})?.innerText || ''`);
const waitText = (d, re, sel = mp, ms) => until(`${d.name} shows ${re}`, () => text(d, sel), (s) => re.test(s), ms);
const fields = (d, values) => d.page(`(() => { for (const [key, value] of Object.entries(${JSON.stringify(values)})) {
  const n = document.querySelector('${mp} [name="' + key + '"]' + (key === 'character_id' ? '[value="' + value + '"]' : ''));
  if (!n) throw new Error('missing field ' + key);
  if (key === 'character_id') n.checked = true; else n.value = value;
  n.dispatchEvent(new Event('change', { bubbles: true }));
} return true; })()`);
const shot = (d, name) => d.main(`async (E, require) => { require('fs').writeFileSync(${JSON.stringify(output)} + '/${name}.png', (await ${W}.webContents.capturePage()).toPNG()); return true; }`).catch((e) => console.log(`(screenshot ${name} failed: ${String(e).slice(0, 80)})`));
const both = (f) => Promise.all(desktops.map(f));
const net = (d) => d.page('window.__game.net');

async function race(n, laps) {
  const [alice, bob] = desktops;
  await until(`race ${n}: host may start`, () => tryClick(alice, `${mp} [data-action=race-start]:not(:disabled)`), Boolean, 180_000);
  const t = Date.now();
  // Nobody touches anything from here to the start line.
  await until(`race ${n}: both on the grid`, () => both(net), (v) => v.every((x) => x && x.karts.length === 8), 180_000);
  await until(`race ${n}: GO`, () => both(net), (v) => v.every((x) => x?.goWallMs), 180_000);
  const go = await both(net);
  check(`race${n}-starts-by-itself`, go.every((x) => x.members.length === 2), `GO ${((Date.now() - t) / 1000).toFixed(1)} s after Start Race; start times ${Math.abs(go[0].goWallMs - go[1].goWallMs).toFixed(0)} ms apart`);
  await both((d) => d.page('(window.__game.debug.autopilot = true)'));
  const karts = await both((d) => d.page(`[...window.__game.world.karts].filter((k) => k.netAgent).map((k) => k.playerName || '').sort().join()`));
  check(`race${n}-names-on-karts`, karts.every((k) => k === 'Alice A,Bob B'), karts.join(' / '));
  return until(`race ${n}: both finish`, async () => {
    const v = await both(net);
    const at = Math.floor((Date.now() - t) / 15_000);
    if (at !== race.at) { race.at = at; console.log(`[+${((Date.now() - T0) / 1000).toFixed(0)}s] laps ${v.map((x) => x?.progress.body?.racers.map((r) => r.laps).join('')).join(' / ')}`); if (at === 3) for (const d of desktops) await shot(d, `race${n}-${d.name}`); }
    await sleep(750);
    return v;
  }, (v) => v.every((x) => x?.progress.ended), laps * 180_000 + 120_000);
}

let cleaning;
const cleanup = () => cleaning ??= (async () => {
  for (const d of [...desktops].reverse()) {
    try { await d.stop(); check(`${d.name}-shutdown`, true); }
    catch (e) { results.push({ id: `${d.name}-shutdown`, ok: false, detail: String(e) }); killGroup(d.child); }
  }
  if (service) { killGroup(service, 'SIGTERM'); await bounded(service.exited, 5000, 'network shutdown').catch(() => killGroup(service)); results.push({ id: 'network-shutdown', ok: !alive(service.pid) }); }
  log?.end();
})();
for (const signal of ['SIGTERM', 'SIGINT']) process.once(signal, () => { results.push({ id: 'interrupted', ok: false, detail: signal }); void cleanup().then(() => { save('results.json', results); process.exit(1); }); });

try {
  const port = await getPort({ host: '127.0.0.1' }), url = `http://127.0.0.1:${port}/`;
  log = fs.createWriteStream(path.join(output, 'network.log'));
  service = spawn(process.env.E4_BOOTSTRAP_BIN || 'kitsune2-bootstrap-srv', ['--listen', `127.0.0.1:${port}`, '--quic-bind-addr', '127.0.0.1:0'], { detached: true, stdio: ['ignore', 'pipe', 'pipe'] });
  runCtx.own('bootstrap', service);
  service.stdout.pipe(log); service.stderr.pipe(log); service.exited = new Promise((r) => service.once('exit', r));
  await until('local network health', async () => { try { return (await fetch(url + 'health', { signal: AbortSignal.timeout(1000) })).ok; } catch { return false; } }, Boolean, 10_000);
  for (const [name, profile] of [['alice', 'a'], ['bob', 'b']]) {
    const d = new Desktop(name, runCtx.profile(profile), output, url);
    d.onSpawn = (child) => runCtx.own(name, child);
    desktops.push(d);
    await d.start();
    await d.identity(expected);
  }
  const [alice, bob] = desktops;
  check('two-players-three-happs', alice.agent !== bob.agent);
  for (const [i, d] of desktops.entries()) await d.main(`async E => { const a = E.screen.getPrimaryDisplay().workArea, w = ${W}; w.setBounds({ x: a.x + Math.floor(a.width / 2) * ${i}, y: a.y, width: Math.min(960, Math.floor(a.width / 2)), height: Math.min(600, a.height) }); w.setAlwaysOnTop(true); return true; }`);
  if (process.env.E68_QUALITY) await both(async (d) => {
    await d.page(`(localStorage.setItem('tkr-quality', ${JSON.stringify(process.env.E68_QUALITY)}), setTimeout(() => location.reload(), 50), true)`);
    await sleep(3000);
    await until(`${d.name} title`, () => d.page('window.__game?.state').catch(() => null), (s) => s === 'title', 60_000);
  });

  // Names: typed in the lobby screen, read by the other through Holochain.
  for (const [d, name] of [[alice, 'Alice A'], [bob, 'Bob B']]) {
    await click(d, '[data-action=multiplayer]');
    await until(`${d.name} name field`, () => d.page(`!!document.querySelector('${mp} [name=player_name]')`));
    await fields(d, { player_name: name });
  }
  await click(alice, `${mp} [data-action=create]`);
  await fields(alice, { name: `E68 ${run}`, capacity: '2', class: '100cc', laps: String(LAPS), character_id: 'rex' });
  await click(alice, `${mp} [data-course="${TRACK}"]`);
  await click(alice, `${mp} [data-action=submit]`);
  const lobby = await until('lobby made', () => alice.page(`document.querySelector('.mp-id')?.dataset.lobbyId`), Boolean);
  await until('Bob sees the lobby', async () => { await tryClick(bob, `${mp} [data-action=refresh]`); await sleep(1000); return tryClick(bob, `[data-lobby-id="${lobby}"] [data-action=join]`); });
  await until('Bob picks a racer', () => bob.page(`!!document.querySelector('${mp} [name=character_id][value=zippy]') && !document.querySelector('${mp} [data-action=submit]')?.disabled`));
  await fields(bob, { character_id: 'zippy' });
  await click(bob, `${mp} [data-action=submit]`);
  await waitText(alice, /Bob B/); await waitText(bob, /Alice A/);
  check('names-in-the-room', true, 'each sees the other’s name, from Holochain');
  await shot(alice, 'room');

  const end = await race(1, LAPS);
  const order = end.map((x) => x.progress.results.map((r) => `${r.place}:${r.name}:${r.time == null ? r.state : r.time.toFixed(3)}`).join(' '));
  check('race1-same-finishing-order', order[0] === order[1], order[0]);
  const humans = end[0].progress.results.filter((r) => !r.ai);
  check('race1-both-players-finish', humans.length === 2 && humans.every((r) => r.state === 'finished'), JSON.stringify(humans));
  const where = await alice.page('window.__game.world.mapId');
  const obstacles = await alice.page('!!window.__game.world.obstacles');
  check('race1-on-the-chosen-course', where === TRACK && obstacles, `${where}, obstacles ${obstacles}`);

  const lines = await until('results saved, checked and signed', () => both((d) => text(d, '.res-panel')), (v) => v.every((s) => /Checked by 1 other computer/i.test(s) && /signed by all 2 players/i.test(s)), 150_000);
  check('results-saved-checked-and-signed', true, lines[1].split('\n').filter((l) => /saved on|signed by all/i.test(l)).join(' | '));
  await shot(alice, 'results-alice'); await shot(bob, 'results-bob');

  // Race again: the host opens the next lobby, the other finds it, and they race once more.
  const t = Date.now();
  await both((d) => click(d, '.res-buttons [data-act=restart]'));
  const ids = await until('both in the next lobby', () => both((d) => d.page(`document.querySelector('${mp} .mp-membership') && document.querySelector('.mp-id').dataset.lobbyId`)), (v) => v[0] && v[0] === v[1]);
  check('race-again-keeps-the-group', ids[0] !== lobby, `${((Date.now() - t) / 1000).toFixed(1)} s`);
  await until('both active', () => both((d) => text(d)), (v) => v.every((s) => /2\/2 active/i.test(s)));
  // Lap Records, read by each from its own Holochain node (not while a race session is open).
  const boards = await until('both read both laps', () => both((d) => d.value('lapBoard', { track_id: TRACK, class: '100cc', limit: 20 })), (v) => v.every((b) => b.laps.length === 2));
  check('lap-records-agree', JSON.stringify(boards[0]) === JSON.stringify(boards[1]), boards[0].laps.map((l) => `${l.character_id} ${l.lap_ms} ms`).join(', '));
  if (process.env.E68_SECOND !== '0') {
    await both((d) => d.page('(window.__game.debug.autopilot = false, true)'));
    const end2 = await race(2, LAPS);
    check('race2-completes', end2.every((x) => x.progress.status === 'completed'));
  }
  const errors = await both((d) => d.page('window.__game.errors()'));
  check('no-game-errors', errors.every((e) => !e.length), JSON.stringify(errors).slice(0, 600));
} catch (error) {
  results.push({ id: 'aborted', ok: false, detail: String(error) });
  console.error(error);
  for (const d of desktops) {
    await shot(d, `${d.name}-failure`);
    for (const [k, f] of [['net', net], ['session', (x) => x.value('sessionStatus')], ['errors', (x) => x.page('window.__game.errors()')], ['text', (x) => x.page('document.body.innerText')]]) {
      try { save(`${d.name}-failure-${k}.json`, await f(d)); } catch { /* best effort */ }
    }
  }
} finally {
  await cleanup();
  save('results.json', results); save('waits.json', elapsedWaits);
  await runCtx.finish({ ok: results.every((r) => r.ok) });
}
const failed = results.filter((r) => !r.ok);
console.log(`${results.length - failed.length}/${results.length} passed; evidence: ${output}; run: ${runCtx.id}`);
process.exitCode = failed.length ? 1 : 0;
