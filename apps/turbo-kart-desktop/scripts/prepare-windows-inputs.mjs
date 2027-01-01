// On Linux: prepares what a Windows build needs and must not rebuild (owner
// decision D2: a rebuilt DNA could get another hash, i.e. another network).
//
//   node scripts/prepare-windows-inputs.mjs
//   TURBO_KART_GAME_DIR=<game at the pinned commit> node scripts/prepare-windows-inputs.mjs
//
// 1. checks release-happs/ (the hApps and DNA hashes of the Linux release named
//    in windows-release-inputs.json, byte for byte) against its pins and against
//    this tree's expected DNA hashes;
// 2. takes the game UI out of the published .deb named in `ui.deb` or, with
//    TURBO_KART_GAME_DIR, packs it with the Linux build's own code (pack-ui.mjs);
//    either way it must have the pinned digest;
// 3. generates the Rust licence inventory for the Windows target;
// 4. writes windows-inputs/, with the digests of everything in inputs.json, which
//    the Windows build and the install check compare against.
//
// A new release: copy its .happ and hash files into release-happs/, run with --pin (after
// checking the release's own SHA256SUMS), and set `source_release`.
import fs from 'fs';
import os from 'os';
import path from 'path';
import { execFileSync } from 'child_process';
import { collectLicenses } from './licenses.mjs';
import { packUi } from './pack-ui.mjs';
import { vendorThree } from './vendor-three.mjs';
import { APP_DIR, INPUTS_DIR, LICENCE_INPUTS, RELEASE, requireFile, requireInputs, sha256, sha256File, step, uiDigest } from './windows-common.mjs';

if (process.platform !== 'linux') throw new Error('prepare-windows-inputs runs on Linux, like the release build');
const tag = 'prepare-win';
const REPO = path.resolve(APP_DIR, '../..');
const HAPPS = path.join(APP_DIR, 'release-happs');
const pin = process.argv.includes('--pin');
fs.rmSync(INPUTS_DIR, { recursive: true, force: true });
fs.mkdirSync(path.join(INPUTS_DIR, 'licenses'), { recursive: true });

for (const [f, want] of Object.entries(RELEASE.files)) {
  const file = path.join(HAPPS, f);
  if (pin) RELEASE.files[f] = { sha256: sha256File(file), size: fs.statSync(file).size };
  else requireFile(file, want.sha256, want.size, `${f} of release ${RELEASE.source_release.version}`);
  fs.copyFileSync(file, path.join(INPUTS_DIR, f));
}

const uiDir = path.join(INPUTS_DIR, 'ui');
if (process.env.TURBO_KART_GAME_DIR) {
  const { packed } = await packUi({ appDir: APP_DIR, repo: REPO, gameDir: path.resolve(process.env.TURBO_KART_GAME_DIR), step: (m) => step(tag, m) });
  for (const [rel, bytes] of packed) {
    fs.mkdirSync(path.dirname(path.join(uiDir, rel)), { recursive: true });
    fs.writeFileSync(path.join(uiDir, rel), bytes);
  }
} else {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'tk-win-inputs-'));
  const deb = path.join(tmp, 'source.deb');
  step(tag, `game UI from ${RELEASE.ui.deb}`);
  execFileSync('curl', ['-fsSL', '--retry', '4', '-o', deb, RELEASE.ui.deb], { stdio: 'inherit' });
  requireFile(deb, RELEASE.ui.deb_sha256, undefined, 'published .deb');
  execFileSync('dpkg-deb', ['-x', deb, path.join(tmp, 'x')]);
  fs.cpSync(path.join(tmp, 'x/opt/Turbo Kart Rally/resources/app.asar.unpacked/resources/ui'), uiDir, { recursive: true });
  fs.rmSync(tmp, { recursive: true, force: true });
}
const ui = uiDigest(uiDir);
if (pin) {
  Object.assign(RELEASE.ui, ui);
  fs.writeFileSync(path.join(APP_DIR, 'windows-release-inputs.json'), JSON.stringify(RELEASE, null, 2) + '\n');
} else if (ui.files !== RELEASE.ui.files || ui.digest !== RELEASE.ui.digest) {
  throw new Error(`the game UI is ${ui.files} files, ${ui.digest}; release ${RELEASE.source_release.version} has ${RELEASE.ui.files}, ${RELEASE.ui.digest}. Is the game at commit ${RELEASE.source_release.game_commit}, and are this tree's crates and npm packages the release's?`);
}

const { files, counts } = collectLicenses({ appDir: APP_DIR, repo: REPO, vendor: await vendorThree(), target: RELEASE.licence_target });
const licences = { rust_crates: counts.crates };
for (const f of LICENCE_INPUTS) {
  const bytes = files.get(`licenses/${f}`);
  fs.writeFileSync(path.join(INPUTS_DIR, 'licenses', f), bytes);
  licences[f] = sha256(bytes);
}
fs.writeFileSync(path.join(INPUTS_DIR, 'inputs.json'), JSON.stringify({
  comment: 'Written by scripts/prepare-windows-inputs.mjs; do not edit.',
  source_release: RELEASE.source_release,
  dna_hashes: JSON.parse(fs.readFileSync(path.join(INPUTS_DIR, 'expected-dna-hashes.json'), 'utf-8')),
  files: RELEASE.files,
  ui: { ...ui, LICENSE: sha256File(path.join(uiDir, 'LICENSE')), NOTICE: sha256File(path.join(uiDir, 'NOTICE')) },
  licences,
}, null, 2) + '\n');
requireInputs();
step(tag, `windows-inputs/ written from release ${RELEASE.source_release.version}: ${counts.crates} Rust crates for ${RELEASE.licence_target}`);
