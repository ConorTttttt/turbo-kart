// Electron main's argument validation for the renderer's kart-net calls.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { validate } from '../src/main/kartNet/validate';

const create = {
  name: 'Cup',
  capacity: 4,
  track_id: 'palm-cove',
  class: '100cc',
  laps: 3,
  character_id: 'rex',
};

const code = (r: ReturnType<typeof validate>) => (r.ok ? 'ok' : r.error.code);

test('well-formed calls pass and are normalised', () => {
  assert.deepEqual(validate('net_init', []), { ok: true, args: {} });
  assert.deepEqual(validate('lobby_list', []), { ok: true, args: { limit: 20 } });
  assert.deepEqual(validate('lobby_list', [50]), { ok: true, args: { limit: 50 } });
  const c = validate('lobby_create', [create]);
  assert.ok(c.ok);
  assert.deepEqual(c.args, { ...create, invite_code: null, relay_urls: [] });
  const j = validate('lobby_join', [{ lobby_id: 'uhCkkAbc_-1', character_id: 'zippy', invite_code: 'secret1' }]);
  assert.ok(j.ok);
  assert.deepEqual(validate('lobby_get', ['uhCkkX']), { ok: true, args: { lobby_id: 'uhCkkX' } });
  // Meaning is the DNA's: an unknown character passes main and is refused by kart-net.
  assert.equal(code(validate('lobby_create', [{ ...create, character_id: 'wario' }])), 'ok');
});

test('wrong shapes, types and sizes are refused as bad_request', () => {
  const bad: [Parameters<typeof validate>[0], unknown[]][] = [
    ['net_init', [{ admin_port: 1 }]],
    ['net_init', [1, 2]],
    ['lobby_list', [0]],
    ['lobby_list', [51]],
    ['lobby_list', [2.5]],
    ['lobby_list', ['10']],
    ['lobby_get', ['']],
    ['lobby_get', ['../../etc/passwd']],
    ['lobby_get', ['a'.repeat(65)]],
    ['lobby_get', [{ lobby_id: 'x' }]],
    ['lobby_leave', [null]],
    ['lobby_create', [null]],
    ['lobby_create', [[create]]],
    ['lobby_create', [{ ...create, extra: 1 }]],
    ['lobby_create', [{ ...create, __proto__: { polluted: 1 } }]],
    ['lobby_create', [{ ...create, capacity: 256 }]],
    ['lobby_create', [{ ...create, capacity: -1 }]],
    ['lobby_create', [{ ...create, laps: '3' }]],
    ['lobby_create', [{ ...create, name: '' }]],
    ['lobby_create', [{ ...create, name: 'x'.repeat(129) }]],
    ['lobby_create', [{ ...create, name: '🏁'.repeat(33) }]],
    ['lobby_create', [{ ...create, invite_code: 'x'.repeat(65) }]],
    ['lobby_create', [{ ...create, relay_urls: ['a', 'b', 'c', 'd', 'e'] }]],
    ['lobby_create', [{ ...create, relay_urls: [1] }]],
    ['lobby_create', [{ name: 'only' }]],
    ['lobby_join', [{ lobby_id: 'x' }]],
    ['lobby_join', [{ lobby_id: 'x', character_id: 'rex', role: 'admin' }]],
  ];
  for (const [cmd, args] of bad) {
    assert.equal(code(validate(cmd, args)), 'bad_request', `${cmd} ${JSON.stringify(args)}`);
  }
  // A class instance is not a plain object.
  class Req {
    name = 'x';
  }
  assert.equal(code(validate('lobby_create', [new Req()])), 'bad_request');
});


test('race operations accept only a lobby ID, never caller-selected admission or endpoint', () => {
  for (const command of ['race_start', 'race_get'] as const) {
    assert.deepEqual(validate(command, ['uhCkkX']), { ok: true, args: { lobby_id: 'uhCkkX' } });
    for (const input of [[], [{ lobby_id: 'x', participants: [] }], ['x', 'extra'], ['../file']]) {
      assert.equal(code(validate(command, input)), 'bad_request');
    }
  }
});

test('session controls cannot select a roster, endpoint, peer address or track', () => {
  for (const command of ['session_start'] as const) {
    assert.equal(validate(command, ['uhCkk-valid']).ok, true);
    assert.equal(validate(command, [{ lobby_id: 'uhCkk-valid', roster: [] }]).ok, false);
    assert.equal(validate(command, ['uhCkk-valid', { endpoint: '127.0.0.1:1' }]).ok, false);
  }
  for (const command of ['session_status', 'session_stop'] as const) {
    assert.equal(validate(command, []).ok, true);
    assert.equal(validate(command, [{ track: 'arbitrary' }]).ok, false);
  }
});

test('player names: main checks shape and size, the DNA decides what a name may contain', () => {
  const agent = `uhCAk${'a'.repeat(48)}`;
  for (const name of ['', 'Conor', 'Zoë 🏁']) assert.deepEqual(validate('player_name_set', [name]), { ok: true, args: { name } });
  for (const bad of ['x'.repeat(65), '🏁'.repeat(17), 7, null, undefined]) assert.equal(code(validate('player_name_set', [bad])), 'bad_request', String(bad));
  assert.deepEqual(validate('player_names', [[agent]]), { ok: true, args: { agents: [agent] } });
  for (const bad of [agent, ['../x'], [1], Array(65).fill(agent)]) assert.equal(code(validate('player_names', [bad])), 'bad_request');
});

test('player drivers: an id to set, and agents to ask about', () => {
  const agent = `uhCAk${'a'.repeat(48)}`;
  for (const driver of ['zippy', 'new_one2']) assert.deepEqual(validate('player_driver_set', [driver]), { ok: true, args: { driver } });
  for (const bad of ['', 'Zippy', 'x'.repeat(17), 'a b', 7, null, undefined]) assert.equal(code(validate('player_driver_set', [bad])), 'bad_request', String(bad));
  assert.deepEqual(validate('player_drivers', [[agent]]), { ok: true, args: { agents: [agent] } });
  for (const bad of [agent, ['../x'], [1], Array(65).fill(agent)]) assert.equal(code(validate('player_drivers', [bad])), 'bad_request');
});

test('results and lap boards: closed shapes and bounds', () => {
  assert.deepEqual(validate('result_save', [31_250]), { ok: true, args: { best_lap_ms: 31_250 } });
  assert.deepEqual(validate('result_save', [null]), { ok: true, args: { best_lap_ms: null } });
  assert.deepEqual(validate('result_checks', ['uhCkkX']), { ok: true, args: { result_id: 'uhCkkX' } });
  const board = { track_id: 'palm-cove', class: '100cc', limit: 20 };
  assert.deepEqual(validate('lap_board', [board]), { ok: true, args: board });
  assert.deepEqual(validate('driver_results', [{ player: 'uhCAkX', limit: 50 }]), { ok: true, args: { player: 'uhCAkX', limit: 50 } });
  for (const p of [{ player: 'a/b', limit: 1 }, { player: 'a' }, { player: 'a', limit: 51 }, 'a']) assert.equal(code(validate('driver_results', [p])), 'bad_request');
  assert.deepEqual(validate('race_signatures', [['uhCkkX']]), { ok: true, args: { lobbies: ['uhCkkX'] } });
  for (const p of ['a', ['a/b'], [1], Array(11).fill('a')]) assert.equal(code(validate('race_signatures', [p])), 'bad_request');
  for (const a of [undefined, 0, -1, 1.5, 600_001, '30000', { best_lap_ms: 1 }]) assert.equal(code(validate('result_save', [a])), 'bad_request');
  for (const a of ['', 'a/b', null]) assert.equal(code(validate('result_checks', [a])), 'bad_request');
  for (const p of [{ limit: 0 }, { limit: 51 }, { track_id: 7 }, { class: 'x'.repeat(9) }, { extra: 1 }]) {
    assert.equal(code(validate('lap_board', [{ ...board, ...p }])), 'bad_request');
  }
});

test('ghosts: closed shapes and bounds', () => {
  const board = { track_id: 'palm-cove', class: '100cc', course_version: 1, week: null, limit: 20 };
  const { limit, ...where } = board;
  const ghost = { ...where, character_id: 'rex', lap_ms: 30_000, line: 'AAAA' };
  for (const week of [null, 2974]) {
    assert.deepEqual(validate('ghost_board', [{ ...board, week }]), { ok: true, args: { ...board, week } });
    assert.deepEqual(validate('ghost_save', [{ ...ghost, week }]), { ok: true, args: { ...ghost, week } });
  }
  assert.deepEqual(validate('ghost_get', ['uhCkkX']), { ok: true, args: { ghost_id: 'uhCkkX' } });
  for (const p of [{ week: undefined }, { week: -1 }, { course_version: 65_536 }, { track_id: 'x'.repeat(33) }, { extra: 1 }]) {
    assert.equal(code(validate('ghost_board', [{ ...board, ...p }])), 'bad_request');
    assert.equal(code(validate('ghost_save', [{ ...ghost, ...p }])), 'bad_request');
  }
  assert.equal(code(validate('ghost_board', [{ ...board, limit: limit + 31 }])), 'bad_request');
  for (const p of [{ lap_ms: 300_001 }, { line: '' }, { line: 'not base64!' }, { line: 'A'.repeat(36_013) }]) assert.equal(code(validate('ghost_save', [{ ...ghost, ...p }])), 'bad_request');
  // The longest line there is still fits one message to the sidecar.
  assert.ok(JSON.stringify({ ...ghost, line: 'A'.repeat(36_012) }).length < 64 * 1024 - 200);
  assert.ok(validate('ghost_save', [{ ...ghost, line: 'A'.repeat(36_012) }]).ok);
});

test('player courses: closed shapes and bounds', () => {
  const id = `uhCEk${'a'.repeat(48)}`;
  const course = { format: 1, name: 'Loop', data: '{}' };
  assert.deepEqual(validate('course_publish', [course]), { ok: true, args: course });
  assert.deepEqual(validate('course_list', [{ skip: 0, limit: 50 }]), { ok: true, args: { skip: 0, limit: 50 } });
  for (const c of ['course_get', 'course_unlist'] as const) {
    assert.deepEqual(validate(c, [id]), { ok: true, args: { course_id: id } });
    for (const v of [undefined, '', `${id}x`, id.replace('E', 'C'), 5]) assert.equal(code(validate(c, [v])), 'bad_request');
  }
  for (const p of [{ format: 0 }, { format: 1.5 }, { name: '' }, { data: 'x'.repeat(16_385) }, { data: {} }, { extra: 1 }]) assert.equal(code(validate('course_publish', [{ ...course, ...p }])), 'bad_request');
  for (const p of [{ skip: -1 }, { limit: 51 }, { limit: 0 }]) assert.equal(code(validate('course_list', [{ skip: 0, limit: 5, ...p }])), 'bad_request');
  // A course of the largest size, all of it escaped, still fits one message to the sidecar.
  assert.ok(JSON.stringify({ ...course, data: '"'.repeat(16_384) }).length < 64 * 1024 - 200);
  const lobby = { name: 'L', capacity: 2, track_id: 'mirror-cove', class: '100cc', laps: 1, character_id: 'rex' };
  assert.equal((validate('lobby_create', [{ ...lobby, course_id: id }]) as any).args.course_id, id);
  assert.ok(!('course_id' in (validate('lobby_create', [lobby]) as any).args));
  assert.equal(code(validate('lobby_create', [{ ...lobby, course_id: 'palm-cove' }])), 'bad_request');
});
