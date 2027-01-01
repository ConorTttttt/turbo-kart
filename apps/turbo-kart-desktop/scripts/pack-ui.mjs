// The game UI exactly as the desktop packages it: the game's runtime files, the
// pinned Three.js and the licence documents. Used by pack-happs.mjs (the Linux
// build) and prepare-windows-inputs.mjs (which must get the same bytes again).
import fs from 'fs';
import path from 'path';
import crypto from 'crypto';
import { missingModules, missingAssets, specifiers, importMap, resolveBare } from './game-modules.mjs';
import { vendorThree } from './vendor-three.mjs';
import { collectLicenses, manifestFor } from './licenses.mjs';

// The game's runtime files; dev/ and docs/ are not shipped. assets/ (kart .glb
// models, portraits) is optional for a game without one. E6.INTERNET.2: the
// original licence (LICENSE, unchanged) and this version's NOTICE are required.
const GAME_FILES = ['index.html', 'src', 'LICENSE', 'NOTICE'];
const OPTIONAL_GAME_FILES = ['assets'];

/** Map(path in the UI → bytes) in packing order, plus the sha256 of all of it. Throws if anything the game needs is missing. */
export async function packUi({ appDir: APP_DIR, repo: REPO, gameDir: GAME_DIR, step }) {
  // E6.5a: the game's pinned Three.js is packaged (vendor-three.json); the packaged
  // import map points at it, so the desktop game needs no CDN at runtime.
  const vendor = await vendorThree();
  const { cdnPrefix, localPrefix } = vendor.manifest;
  step(`packing the game from ${GAME_DIR}`);
  const uiDigest = crypto.createHash('sha256');
  const packed = new Map();
  const licences = [];
  const addFile = (abs, rel, bytes) => {
    let data = bytes ?? fs.readFileSync(abs);
    if (rel === 'index.html') {
      const html = data.toString('utf-8');
      if (!html.includes(cdnPrefix)) throw new Error(`index.html no longer imports ${cdnPrefix}: update vendor-three.json`);
      data = Buffer.from(html.split(cdnPrefix).join(localPrefix), 'utf-8');
    }
    packed.set(rel, data);
    uiDigest.update(`${rel}\0`).update(data);
  };
  const walk = (abs, rel) => {
    if (fs.statSync(abs).isDirectory()) {
      for (const name of fs.readdirSync(abs).sort()) walk(path.join(abs, name), `${rel}/${name}`);
    } else {
      addFile(abs, rel);
    }
  };
  for (const f of GAME_FILES) {
    const abs = path.join(GAME_DIR, f);
    if (!fs.existsSync(abs)) throw new Error(`Game file missing: ${abs}`);
    walk(abs, f);
  }
  for (const f of OPTIONAL_GAME_FILES) {
    const abs = path.join(GAME_DIR, f);
    if (fs.existsSync(abs)) walk(abs, f);
  }
  addFile(path.join(APP_DIR, 'assets', 'icon.png'), 'icon.png');
  {
    // Exactly the vendored files the game's module graph reaches.
    const imports = importMap(packed.get('index.html'));
    const vendorRoot = localPrefix.replace(/^\.\//, '');
    const queue = [...packed.keys()].filter((f) => f.endsWith('.js') || f.endsWith('.mjs'));
    let added = 0;
    while (queue.length) {
      const file = queue.shift();
      for (const spec of specifiers(packed.get(file).toString('utf-8'))) {
        let target = null;
        if (spec.startsWith('./') || spec.startsWith('../')) target = path.posix.normalize(path.posix.join(path.posix.dirname(file), spec));
        else if (!/^[a-z][a-z0-9+.-]*:/i.test(spec) && !spec.startsWith('/')) { const t = resolveBare(imports, spec); if (t && t.startsWith('./')) target = path.posix.normalize(t.slice(2)); }
        if (!target || !target.startsWith(vendorRoot) || packed.has(target)) continue;
        const bytes = vendor.read(target.slice(vendorRoot.length));
        if (!bytes) throw new Error(`vendored ${vendor.manifest.package}@${vendor.manifest.version} has no ${target}`);
        addFile(null, target, bytes); added++;
        queue.push(target);
      }
    }
    step(`vendored ${vendor.manifest.package}@${vendor.manifest.version} (${vendor.manifest.integrity.slice(0, 19)}…): ${added} files`);
  }
  {
    // E6.INTERNET.2: licence and notice files (licenses.mjs), for About / Licences
    // in the game and as installed files (resources/licenses/).
    const { files, documents, counts } = collectLicenses({ appDir: APP_DIR, repo: REPO, vendor });
    for (const [rel, bytes] of files) addFile(null, rel, bytes);
    const gameLicense = fs.readFileSync(path.join(GAME_DIR, 'LICENSE'));
    if (!packed.get('LICENSE').equals(gameLicense)) throw new Error('packaged LICENSE differs from the game\'s original LICENSE');
    const manifest = manifestFor(documents, packed);
    addFile(null, 'licenses/manifest.json', manifest);
    licences.push('LICENSE', 'NOTICE', ...files.keys(), 'licenses/manifest.json');
    step(`licences: ${documents.length} documents (${counts.crates} Rust crates, ${counts.npm} npm packages), LICENSE sha256 ${crypto.createHash('sha256').update(gameLicense).digest('hex')}`);
  }
  {
    // Every module the game imports must be in the package (game-modules.mjs).
    const missing = missingModules(packed);
    if (missing.length) {
      throw new Error(`The packaged game is missing modules:\n  ${missing.join('\n  ')}`);
    }
    step(`module check: every import of the ${packed.size} packaged UI files resolves`);
    const assets = missingAssets(packed);
    if (assets.length) {
      throw new Error(`The packaged game is missing assets:\n  ${assets.join('\n  ')}`);
    }
    step('asset check: every ./assets/ URL of the packaged scripts is packaged');
  }
  return { packed, licences, digest: uiDigest.digest('hex') };
}
