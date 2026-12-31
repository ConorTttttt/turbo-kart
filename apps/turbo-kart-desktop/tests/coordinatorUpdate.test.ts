// Bringing the coordinator zomes of an already installed app up to date.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { gzipSync } from 'node:zlib';
import { encode } from '@msgpack/msgpack';
import type { AppInfo } from '@holochain/client';
import { readCoordinators, rememberCoordinators, updateCoordinators } from '../src/main/coordinatorUpdate';

const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'coord-'));
const applied = path.join(dir, 'applied.json');
const cell_id = [new Uint8Array(39).fill(1), new Uint8Array(39).fill(2)];
const app = { cell_info: { dir: [{ type: 'provisioned', value: { cell_id } }] } } as unknown as AppInfo;

function happ(file: string, wasm: number) {
  const pack = (v: unknown) => gzipSync(encode(v));
  const zomes = [{ name: 'z', hash: null, path: 'z.wasm', dependencies: [{ name: 'zi' }] }];
  const dna = pack({ manifest: { coordinator: { zomes } }, resources: { 'z.wasm': new Uint8Array([wasm]), 'zi.wasm': new Uint8Array([9]) } });
  const out = path.join(dir, file);
  fs.writeFileSync(out, pack({ manifest: { roles: [{ name: 'dir', dna: { path: 'dir.dna' } }] }, resources: { 'dir.dna': dna } }));
  return out;
}

test('an installed app gets new coordinators once, and only the coordinators', async () => {
  const calls: any[] = [];
  const admin = { updateCoordinators: async (r: unknown) => void calls.push(r) };
  const v1 = happ('1.happ', 1);
  const v2 = happ('2.happ', 2);
  rememberCoordinators(applied, Object.fromEntries(readCoordinators(v1).map((c) => [c.role, c.digest])));
  assert.deepEqual(await updateCoordinators(admin, app, v1, applied), [], 'fresh install: nothing to do');
  assert.deepEqual(await updateCoordinators(admin, app, v2, applied), ['dir']);
  assert.deepEqual(await updateCoordinators(admin, app, v2, applied), []);
  assert.equal(calls.length, 1);
  assert.deepEqual(calls[0].cell_id, cell_id);
  assert.deepEqual(Object.keys(calls[0].source.value.resources), ['z.wasm']);
});

test('a profile from before this file existed is updated, and a failure is tried again', async () => {
  fs.rmSync(applied);
  const v2 = happ('2.happ', 2);
  await assert.rejects(updateCoordinators({ updateCoordinators: () => Promise.reject(new Error('no')) }, app, v2, applied));
  assert.deepEqual(await updateCoordinators({ updateCoordinators: async () => undefined }, app, v2, applied), ['dir']);
});
