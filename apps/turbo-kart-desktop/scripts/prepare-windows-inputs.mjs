// On Linux: prepares what a Windows build needs and must not rebuild (owner
// decision D2: a rebuilt DNA could get another hash, i.e. another network).
//
//   node scripts/prepare-windows-inputs.mjs [<path to the .deb>]    (yarn prepare:win-inputs)
//
// 1. takes the Linux .deb pinned in windows-release-inputs.json (downloaded
//    unless a path is given) and refuses any other sha256;
// 2. copies its hApps, DNA hashes and game UI into windows-inputs/, unchanged;
//    the DNA hashes must equal this tree's expected-dna-hashes.json;
// 3. generates the Rust licence inventory for the Windows target;
// 4. writes windows-inputs/inputs.json: sha256/size of each of those files,
//    which the Windows build and the install check compare against.
// A new release only needs `source_release` changed.
import fs from 'fs';
import os from 'os';
import path from 'path';
import { execFileSync } from 'child_process';
import { collectLicenses } from './licenses.mjs';
import { vendorThree } from './vendor-three.mjs';
import { APP_DIR, INPUTS_DIR, LICENCE_INPUTS, RELEASE, requireDnaHashes, requireFile, requireInputs, sha256, sha256File, step, uiDigest } from './windows-common.mjs';

if (process.platform !== 'linux') throw new Error('prepare-windows-inputs runs on Linux (it unpacks a .deb)');
const tag = 'prepare-win';
const src = RELEASE.source_release;
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'tk-win-inputs-'));
try {
  let deb = process.argv[2];
  if (!deb) {
    deb = path.join(tmp, 'source.deb');
    step(tag, `downloading ${src.url}`);
    execFileSync('curl', ['-fsSL', '--retry', '4', '-o', deb, src.url], { stdio: 'inherit' });
  }
  requireFile(deb, src.sha256, undefined, `Linux release ${src.version}`);
  const x = path.join(tmp, 'x');
  execFileSync('dpkg-deb', ['-x', deb, x]);
  const res = path.join(x, 'opt', 'Turbo Kart Rally', 'resources', 'app.asar.unpacked', 'resources');

  fs.rmSync(INPUTS_DIR, { recursive: true, force: true });
  fs.mkdirSync(path.join(INPUTS_DIR, 'licenses'), { recursive: true });
  const names = ['gaming_platform.happ', 'kangaroo.happ', 'expected-dna-hashes.json'];
  for (const f of names) fs.copyFileSync(path.join(res, f), path.join(INPUTS_DIR, f));
  fs.cpSync(path.join(res, 'ui'), path.join(INPUTS_DIR, 'ui'), { recursive: true });
  const dna_hashes = JSON.parse(fs.readFileSync(path.join(APP_DIR, 'expected-dna-hashes.json'), 'utf-8'));
  requireDnaHashes(path.join(INPUTS_DIR, 'expected-dna-hashes.json'), dna_hashes);

  const { files, counts } = collectLicenses({ appDir: APP_DIR, repo: path.resolve(APP_DIR, '../..'), vendor: await vendorThree(), target: RELEASE.licence_target });
  const licences = {};
  for (const f of LICENCE_INPUTS) {
    const bytes = files.get(`licenses/${f}`);
    fs.writeFileSync(path.join(INPUTS_DIR, 'licenses', f), bytes);
    licences[f] = sha256(bytes);
  }

  const ui = path.join(INPUTS_DIR, 'ui');
  fs.writeFileSync(path.join(INPUTS_DIR, 'inputs.json'), JSON.stringify({
    comment: 'Written by scripts/prepare-windows-inputs.mjs; do not edit.',
    source_release: src,
    dna_hashes,
    files: Object.fromEntries(names.map((f) => [f, { sha256: sha256File(path.join(INPUTS_DIR, f)), size: fs.statSync(path.join(INPUTS_DIR, f)).size }])),
    ui: { ...uiDigest(ui), LICENSE: sha256File(path.join(ui, 'LICENSE')), NOTICE: sha256File(path.join(ui, 'NOTICE')) },
    licences: { ...licences, rust_crates: counts.crates },
  }, null, 2) + '\n');
  requireInputs();
  step(tag, `windows-inputs/ written from ${src.version}: ${counts.crates} Rust crates for ${RELEASE.licence_target}`);
} finally {
  fs.rmSync(tmp, { recursive: true, force: true });
}
