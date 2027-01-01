import { createHash } from 'node:crypto';
import fs from 'node:fs';
import { gunzipSync } from 'node:zlib';
import { decode } from '@msgpack/msgpack';
import type { AdminWebsocket, AppInfo, CoordinatorBundle, ZomeManifest } from '@holochain/client';

/**
 * Coordinator zomes hold the functions the app calls. They are not part of the
 * DNA hash, so a newer app can bring new ones to a player who already has the
 * hApps installed: same network, same player key, same history.
 */

interface Bundle<M> {
  manifest: M;
  resources: Record<string, Uint8Array>;
}
interface HappManifest {
  roles: { name: string; dna: { path?: string | null } }[];
}
interface PackedDnaManifest {
  coordinator: { zomes: ZomeManifest[] };
}

export interface RoleCoordinators {
  role: string;
  /** Changes whenever the zomes do. */
  digest: string;
  bundle: CoordinatorBundle;
}

const unpack = <M>(bytes: Uint8Array) => decode(gunzipSync(bytes)) as Bundle<M>;

/** The coordinator zomes packed in a .happ file, per role. */
export function readCoordinators(happPath: string): RoleCoordinators[] {
  const happ = unpack<HappManifest>(fs.readFileSync(happPath));
  return happ.manifest.roles.map(({ name: role, dna: { path } }) => {
    const packed = path ? happ.resources[path] : undefined;
    if (!packed) throw new Error(`no DNA for role ${role} in ${happPath}`);
    const dna = unpack<PackedDnaManifest>(packed);
    const zomes = dna.manifest.coordinator.zomes;
    const hash = createHash('sha256').update(JSON.stringify(zomes));
    const resources: Record<string, Uint8Array> = {};
    for (const { path: file } of zomes) {
      const wasm = file ? dna.resources[file] : undefined;
      if (!file || !wasm) throw new Error(`no wasm for ${file} in role ${role}`);
      resources[file] = wasm;
      hash.update(wasm);
    }
    return { role, digest: hash.digest('hex'), bundle: { manifest: { zomes }, resources } };
  });
}

function readApplied(file: string): Record<string, string> {
  try {
    const v = JSON.parse(fs.readFileSync(file, 'utf-8'));
    return v && typeof v === 'object' ? v : {};
  } catch {
    return {}; // First run of a version that keeps this file.
  }
}

/**
 * Gives an already installed app the coordinator zomes this version came with.
 * `appliedFile` remembers what was applied, so that an ordinary start does
 * nothing. Returns the roles updated.
 */
export async function updateCoordinators(
  admin: Pick<AdminWebsocket, 'updateCoordinators'>,
  installed: AppInfo,
  happPath: string,
  appliedFile: string
): Promise<string[]> {
  const applied = readApplied(appliedFile);
  const updated: string[] = [];
  for (const { role, digest, bundle } of readCoordinators(happPath)) {
    if (applied[role] === digest) continue;
    const cell = installed.cell_info[role]?.find((c) => c.type === 'provisioned');
    if (!cell) continue;
    await admin.updateCoordinators({
      cell_id: cell.value.cell_id,
      source: { type: 'bundle', value: bundle },
    });
    rememberCoordinators(appliedFile, { [role]: digest });
    updated.push(role);
  }
  return updated;
}

/** Notes what a fresh install brought, so that the next start has nothing to do. */
export function rememberCoordinators(appliedFile: string, digests: Record<string, string>) {
  fs.writeFileSync(appliedFile, JSON.stringify({ ...readApplied(appliedFile), ...digests }, null, 2));
}
