// E7.WINDOWS.1: shared checks for the Windows package (prepare on Linux,
// build and verify on Windows). Pins: windows-release-inputs.json
// and windows-inputs/inputs.json.
import crypto from 'crypto';
import fs from 'fs';
import path from 'path';
import { fileURLToPath } from 'url';

// fileURLToPath: correct for Windows drive letters and paths with spaces.
export const APP_DIR = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
export const INPUTS_DIR = path.join(APP_DIR, 'windows-inputs');
/** What is pinned in the tree: the Linux release to take files from, and the native binaries. */
export const RELEASE = JSON.parse(fs.readFileSync(path.join(APP_DIR, 'windows-release-inputs.json'), 'utf-8'));
/** The release's files prepare-windows-inputs.mjs verified, plus what it generated. */
export const inputs = () => JSON.parse(fs.readFileSync(path.join(INPUTS_DIR, 'inputs.json'), 'utf-8'));
export const LICENCE_INPUTS = ['three.js-LICENSE.txt', 'CAL-1.0.txt', 'RUST-CRATES.txt'];

export const sha256 = (bytes) => crypto.createHash('sha256').update(bytes).digest('hex');
export const sha256File = (file) => sha256(fs.readFileSync(file));

/** Throws unless `file` exists and has `want` as sha256 (and `size`, if given). */
export function requireFile(file, want, size, what = path.basename(file)) {
  if (!fs.existsSync(file)) throw new Error(`${what}: ${file} is missing`);
  const got = sha256File(file);
  if (got !== want) throw new Error(`${what}: sha256 ${got} differs from the pinned ${want} (${file})`);
  if (size !== undefined && fs.statSync(file).size !== size) throw new Error(`${what}: size ${fs.statSync(file).size} differs from the pinned ${size}`);
  return got;
}

/** Every file under `dir`, as './a/b' paths in byte order. */
export function treeFiles(dir, rel = '.') {
  const out = [];
  for (const e of fs.readdirSync(path.join(dir, rel), { withFileTypes: true })) {
    const r = `${rel}/${e.name}`;
    if (e.isDirectory()) out.push(...treeFiles(dir, r));
    else if (e.isFile()) out.push(r);
  }
  return out.sort((a, b) => Buffer.compare(Buffer.from(a), Buffer.from(b)));
}

/** sha256 of the lines '<sha256>  ./<path>\n' of every file, in byte order: { files, digest }. */
export function uiDigest(uiDir) {
  const files = treeFiles(uiDir);
  const lines = files.map((f) => `${sha256File(path.join(uiDir, f))}  ${f}\n`).join('');
  return { files: files.length, digest: sha256(lines) };
}

export function requireUi(uiDir) {
  const { ui } = inputs();
  const { files, digest } = uiDigest(uiDir);
  if (files !== ui.files || digest !== ui.digest) {
    throw new Error(`game UI in ${uiDir}: ${files} files, digest ${digest}; expected ${ui.files} files, ${ui.digest}`);
  }
  return digest;
}

/** The DNA hashes file must name exactly `want` (by default: the prepared inputs'). */
export function requireDnaHashes(file, want = inputs().dna_hashes) {
  const got = JSON.parse(fs.readFileSync(file, 'utf-8'));
  for (const [role, hash] of Object.entries(want)) {
    if (got[role] !== hash) throw new Error(`${file}: ${role} is ${got[role]}, expected ${hash}`);
  }
  if (Object.keys(got).length !== Object.keys(want).length) throw new Error(`${file}: unexpected roles ${Object.keys(got)}`);
}

/** windows-inputs/ is complete, unchanged, from the pinned release, and on this tree's DNA hashes. */
export function requireInputs(dir = INPUTS_DIR) {
  const pins = inputs();
  if (pins.source_release.deb_sha256 !== RELEASE.source_release.deb_sha256) throw new Error(`windows-inputs/ comes from ${pins.source_release.version}, windows-release-inputs.json pins ${RELEASE.source_release.version}: run prepare-windows-inputs.mjs again`);
  for (const [f, { sha256: want, size }] of Object.entries(RELEASE.files)) requireFile(path.join(dir, f), want, size);
  requireDnaHashes(path.join(dir, 'expected-dna-hashes.json'));
  // Every network this tree knows must be pinned, and be the release's.
  const hashFiles = (names) => names.filter((f) => /^expected-.*\.json$/.test(f)).sort();
  const mine = hashFiles(fs.readdirSync(APP_DIR));
  const pinned = hashFiles(Object.keys(RELEASE.files));
  if (mine.join() !== pinned.join()) throw new Error(`this tree has ${mine.join(', ')}; windows-release-inputs.json pins ${pinned.join(', ')}`);
  for (const f of pinned) requireDnaHashes(path.join(APP_DIR, f), JSON.parse(fs.readFileSync(path.join(dir, f), 'utf-8')));
  requireUi(path.join(dir, 'ui'));
  for (const f of LICENCE_INPUTS) requireFile(path.join(dir, 'licenses', f), pins.licences[f]);
}

export function step(tag, msg) {
  console.log(`[${tag}] ${msg}`);
}
