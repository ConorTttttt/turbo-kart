// One computer of a two-computer race with the packaged app's own files: real
// Electron, conductor, Lair, networking helper and game, driven through the
// game's own menus. Run one as host and one as guest, on any two systems:
//
//   npx asar extract <...>/resources/app.asar <dir>      (or <dir> = this built tree)
//   APP_ROOT=<dir> ROLE=host|guest LOBBY=<shared name> node scripts/two-computer-race-test.mjs
//
// The packaged .exe refuses a debugger (its fuses), so this runs the extracted
// app in the stock Electron from node_modules. It joins the app's real network
// under a throwaway profile, and leaves before the race ends, so no result or
// lap time is published. Evidence: test-results/two-computer/.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { execFileSync, spawn } from 'node:child_process';
import { setTimeout as sleep } from 'node:timers/promises';
import getPort from 'get-port';

const { APP_ROOT, ROLE = 'guest', LOBBY, GAME_RELAY } = process.env;
if (!APP_ROOT || !LOBBY) throw new Error('set APP_ROOT and LOBBY');
const HOST = ROLE === 'host', WIN = process.platform === 'win32';
const OUT = path.resolve('test-results/two-computer');
fs.mkdirSync(OUT, { recursive: true });
const T0 = Date.now();
const log = (...a) => console.log(`[${ROLE} +${((Date.now() - T0) / 1000).toFixed(0)}s]`, ...a);
const report = { role: ROLE, platform: `${process.platform} ${os.release()}`, passed: [] };
const pass = (what, detail = '') => { report.passed.push({ what, detail }); log('PASS', what, typeof detail === 'string' ? detail : JSON.stringify(detail)); };

async function until(what, ms, read, every = 500) {
  const end = Date.now() + ms;
  for (let last; ; await sleep(every)) {
    if (exited) throw new Error(`the app exited (${exited}) while waiting for: ${what}`);
    try { const v = await read(); if (v) return v; last = v; } catch (e) { last = String(e?.message ?? e).slice(0, 300); }
    if (Date.now() > end) throw new Error(`${what}: not within ${ms / 1000} s; last: ${last}`);
  }
}

// ---- the app and its main process
const port = await getPort({ host: '127.0.0.1' });
const hook = path.join(OUT, 'software-rendering.cjs');
// These machines have no graphics card.
fs.writeFileSync(hook, `const M = require('module'), load = M._load; let done;
M._load = function (r, ...a) { const e = load.call(this, r, ...a); if (r === 'electron' && !done && e?.app) { done = true; e.app.commandLine.appendSwitch('enable-unsafe-swiftshader'); } return e; };
`);
const electron = path.resolve('node_modules/electron/dist', WIN ? 'electron.exe' : 'electron');
const args = [path.resolve(APP_ROOT), '--profile', `test-${ROLE}`, ...(GAME_RELAY ? ['--game-relay-url', GAME_RELAY] : []), ...(WIN ? [] : ['--no-sandbox'])];
const appLog = path.join(OUT, `${ROLE}-app.log`);
const fd = fs.openSync(appLog, 'w');
let exited;
const env = { ...process.env, NODE_OPTIONS: `--inspect=127.0.0.1:${port} --require ${JSON.stringify(hook.replaceAll('\\', '/'))}` };
delete env.ELECTRON_RUN_AS_NODE;
const app = spawn(electron, args, { env, stdio: ['ignore', fd, fd], detached: !WIN });
app.once('exit', (c, s) => { exited = `${c ?? s}`; });
app.once('error', (e) => { exited = String(e); });
const killAll = () => { try { WIN ? execFileSync('taskkill', ['/pid', String(app.pid), '/T', '/F'], { stdio: 'ignore' }) : process.kill(-app.pid, 'SIGKILL'); } catch { /* gone */ } };

let cdp, nextId = 1;
const pending = new Map();
async function connect() {
  const target = await until('main process inspector', 60_000, async () => (await (await fetch(`http://127.0.0.1:${port}/json/list`)).json())[0]);
  cdp = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((res, rej) => { cdp.onopen = res; cdp.onerror = rej; });
  cdp.onmessage = ({ data }) => { const m = JSON.parse(data); pending.get(m.id)?.(m); pending.delete(m.id); };
}
async function main(fn) {
  const id = nextId++;
  const reply = new Promise((r) => pending.set(id, r));
  cdp.send(JSON.stringify({ id, method: 'Runtime.evaluate', params: { expression: `(${fn})(process.mainModule.require('electron'), process.mainModule.require)`, awaitPromise: true, returnByValue: true } }));
  const m = await Promise.race([reply, sleep(60_000).then(() => { throw new Error('no answer from the app in 60 s'); })]);
  const bad = m.error ?? m.result.exceptionDetails;
  if (bad) throw new Error(bad.exception?.description ?? JSON.stringify(bad));
  return m.result.result.value;
}
const W = "E.BrowserWindow.getAllWindows().find(w => w.webContents.getURL().startsWith('webhapp://webhappwindow'))";
const page = (code) => main(`async (E) => ${W}.webContents.executeJavaScript(${JSON.stringify(code)}, true)`);
const shot = async (name) => {
  try {
    const { png, small } = await main(`async (E) => { const i = await ${W}.webContents.capturePage(); return { png: i.toPNG().toString('base64'), small: i.resize({ width: 960 }).toJPEG(60).toString('base64') }; }`);
    fs.writeFileSync(path.join(OUT, `${ROLE}-${name}.png`), Buffer.from(png, 'base64'));
    console.log(`PICTURE ${ROLE}-${name} ${small}`); // readable where only the log can be fetched
  }
  catch (e) { log(`(no picture ${name}: ${e.message})`); }
};

// ---- the game's menus
const click = (sel) => page(`(() => { const n = document.querySelector(${JSON.stringify(sel)}); if (!n || n.disabled) throw new Error('not available: ${sel.replaceAll("'", '')}'); n.click(); return true; })()`);
const idle = () => page(`(() => { const m = document.querySelector('.multiplayer-screen'); return m && m.getAttribute('aria-busy') !== 'true' && !m.classList.contains('mp-working'); })()`);
const act = (sel, ms = 60_000) => until(`click ${sel}`, ms, async () => (await idle()) && click(sel));
const text = () => page(`document.querySelector('.multiplayer-screen')?.textContent ?? ''`);
const says = (wanted, ms) => until(`the menu to say "${wanted}"`, ms, async () => (await text()).includes(wanted));
const fields = (values) => page(`(() => { for (const [k, v] of Object.entries(${JSON.stringify(values)})) {
  const n = document.querySelector('.multiplayer-screen [name="' + k + '"]' + (k === 'character_id' ? '[value="' + v + '"]' : ''));
  if (!n) throw new Error('no field ' + k);
  if (n.type === 'radio' || n.type === 'checkbox') n.checked = k === 'character_id' ? true : v; else n.value = v;
  n.dispatchEvent(new Event('change', { bubbles: true })); } return true; })()`);
const karts = () => page(`(() => { const g = window.__game; return g?.net && JSON.parse(JSON.stringify({ state: g.state, net: g.net })); })()`);

let failed, logs;
try {
  await connect();
  await until('the game window', 240_000, () => main(`async (E) => { const w = ${W}; return !!w && !w.webContents.isLoading(); }`));
  pass('the app starts and shows the game', `${Math.round((Date.now() - T0) / 1000)} s`);
  await until('title screen', 120_000, async () => (await page('window.__game?.state')) === 'title');
  await shot('1-title');
  await click('[data-action=multiplayer]');
  await says('lobbies', 180_000);
  pass('Multiplayer opens, connected to Holochain');
  let lobbyId;
  if (HOST) {
    await act('.multiplayer-screen [data-action=create]');
    await fields({ name: LOBBY, capacity: '2', class: '100cc', laps: '3', character_id: 'rex' });
    await act('.multiplayer-screen [data-action=submit]');
    await says('You are an active member', 120_000);
    lobbyId = await page(`document.querySelector('.mp-id').dataset.lobbyId`);
    pass('lobby created');
    await says('2/2 active', 900_000);
    pass('the other computer joined the lobby');
    await shot('2-lobby');
    await until('race start', 180_000, async () => { await act('[data-action=race-start]', 5000); return true; }, 2000);
  } else {
    lobbyId = await until('the host lobby to be listed', 900_000, async () => {
      await act('.multiplayer-screen [data-action=refresh]', 5000).catch(() => null);
      return page(`[...document.querySelectorAll('[data-lobby-id]')].find((n) => n.textContent.includes(${JSON.stringify(LOBBY)}) && n.querySelector('[data-action=join]:not(:disabled)'))?.dataset.lobbyId`);
    }, 2000);
    pass('sees the other computer\'s lobby');
    await act(`[data-lobby-id="${lobbyId}"] [data-action=join]`);
    await fields({ character_id: 'zippy' });
    await act('.multiplayer-screen [data-action=submit]');
    await says('You are an active member', 180_000);
    pass('joined the lobby');
    await shot('2-lobby');
  }
  await says('Admission locked', 300_000);
  await act('[data-action=enter-race]', 120_000);
  let status;
  await until('the race scene', 300_000, async () => {
    const s = await page(`document.querySelector('.mp-race-status')?.textContent ?? ''`);
    if (s && s !== status) log('race status:', status = s);
    const again = await page(`(() => { const b = document.querySelector('[data-action=enter-race]'); return !!b && !b.disabled; })()`);
    if (again) await click('[data-action=enter-race]').catch(() => null);
    return (await karts())?.net?.karts?.length >= 2;
  }, 2000);
  pass('both computers are in the same race');
  await page('(window.__game.debug.autopilot = true, true)');
  await until('the countdown to finish', 150_000, async () => { const k = await karts(); return k.net.schedule && k.net.msUntilGo <= 0; }, 1000);
  pass('the race started');
  const a = await karts(); await sleep(20_000); await shot('3-race');
  const b = await karts(); await sleep(15_000); await shot('4-race');
  const fps = await page(`new Promise((r) => { let n = 0; const t = performance.now(); (function f() { n++; performance.now() - t < 5000 ? requestAnimationFrame(f) : r(Math.round(n / 5)); })(); })`);
  report.before = a; report.after = b; report.session = await page(`window.kartNet.sessionStatus().catch((e) => String(e.message))`);
  const moved = b.net.karts.filter((k) => k.agent).map((k) => { const p = a.net.karts.find((x) => x.agent === k.agent); return { you: k.player, moved_m: p ? Math.round(Math.hypot(k.pos[0] - p.pos[0], k.pos[2] - p.pos[2])) : null }; });
  log('karts', JSON.stringify(moved), 'fps', fps, 'session', JSON.stringify(report.session).slice(0, 1500));
  if (moved.length < 2 || moved.some((m) => !(m.moved_m > 3))) { log('first kart', JSON.stringify(b.net.karts[0])); throw new Error('a player\'s kart did not move on this screen'); }
  pass('both players\' karts drive on this screen', { moved, fps });
  const off = fs.readFileSync(appLog, 'utf-8').split('\n').filter((l) => / is off: /.test(l));
  if (off.length) throw new Error(`a Holochain app beside the race is off: ${off.join(' | ').slice(0, 1000)}`);
  pass('no Holochain app is off (results, ghost laps, player courses)');
  await sleep(HOST ? 20_000 : 5_000); // the guest leaves first
} catch (e) {
  failed = e; log('FAIL', e.message); report.error = e.message;
  if (cdp) { logs = await main(`async (E) => E.app.getPath('logs')`).catch(() => undefined); await page(`window.kartNet.sessionStatus().catch((e) => String(e.message))`).then((v) => log('session', JSON.stringify(v).slice(0, 4000))).catch(() => null); await karts().then((k) => log('race', JSON.stringify({ ...k.net, karts: undefined }).slice(0, 3000))).catch(() => null); await shot('9-failed'); await text().then((t) => log('menu:', t.slice(0, 800))).catch(() => null); }
} finally {
  try { await main('async (E) => { setTimeout(() => E.app.quit(), 50); return true; }'); cdp.close(); await until('quit', 30_000, () => exited).catch((e) => { if (exited === undefined) throw e; }); if (!failed) pass('the app quits'); } catch { /* killed below */ }
  killAll();
  fs.writeFileSync(path.join(OUT, `${ROLE}-report.json`), JSON.stringify(report, null, 2));
  const profile = logs && fs.existsSync(logs) ? fs.readdirSync(logs).filter((f) => f.endsWith('.log')).map((f) => fs.readFileSync(path.join(logs, f), 'utf-8')).join('\n') : '';
  const lines = `${fs.readFileSync(appLog, 'utf-8')}\n${profile}`.split('\n').filter((l) => !/diag /.test(l));
  console.log(lines.filter((l) => /STARTUP|KART-NET|rror/.test(l)).slice(0, failed ? 120 : 25).map((l) => l.slice(0, 300)).join('\n'));
}
console.log(failed ? 'RESULT FAIL' : 'RESULT PASS');
process.exit(failed ? 1 : 0);
