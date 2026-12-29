import assert from 'node:assert/strict';
import test from 'node:test';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { gunzipSync, gzipSync } from 'node:zlib';
import { fixture } from '../../../../core/shell/tests/support/support.js';

test('map history is owner-only, scoped to one requested tile, and withdrawn with the shared generation', async (t) => {
  const f = await fixture();
  t.after(f.close);
  const owner = await f.client();
  const member = await f.client('member@dispatch.test');
  const path = '/api/platform/map-data';
  const day = '2026-12-22';
  const root = join(f.root, 'data/preview/route-maps');
  const shared = join(root, 'shared');
  mkdirSync(shared, { recursive: true });
  const { base } = await owner.read(path);
  const version = 'a'.repeat(32);
  const active = { base, version, edition: 'demo', bounds: [1, 1, 2, 2] };
  const publish = (bounds: number[]) =>
    writeFileSync(join(shared, 'current.json'), JSON.stringify({ ...active, bounds }));
  publish(active.bounds);
  f.database('data/preview/route-maps/history.sqlite', (db) => {
    db.exec(
      'CREATE TABLE days(day TEXT PRIMARY KEY,report TEXT); CREATE TABLE cells(id INTEGER PRIMARY KEY,state TEXT,name TEXT,series TEXT); CREATE TABLE details(id INTEGER PRIMARY KEY,data BLOB); CREATE TABLE places(term TEXT COLLATE NOCASE, id INTEGER, low INTEGER, high INTEGER, PRIMARY KEY(term,id)) WITHOUT ROWID',
    );
    db.prepare('INSERT INTO days VALUES(?,?)').run(
      day,
      JSON.stringify({ day, shared: version, base, edition: 'demo', stamp: [54321] }),
    );
    db.prepare('INSERT INTO cells VALUES(?,?,?,?)').run(
      12,
      'CA',
      'Sample area',
      JSON.stringify([[day, 1, 1, 1]]),
    );
    db.prepare('INSERT INTO places VALUES(?,?,?,?)').run('Sample St, Test City', 12, 102, 108);
    db.prepare('INSERT INTO cells VALUES(?,?,?,?)').run(
      16396,
      'OR',
      'North',
      JSON.stringify([[day, 4, 3, 3]]),
    );
    const add = db.prepare('INSERT INTO details VALUES(?,?)');
    add.run(12, gzipSync(JSON.stringify({ roofs: ['selected'] })));
    add.run(13, gzipSync(JSON.stringify({ roofs: ['other'] })));
  });
  for (const suffix of [
    '',
    '?tile=12',
    '?state=CA',
    '?x=0&y=12&width=1&height=1',
    '?find=Sam',
    '/lookups',
  ]) {
    const answer = await member.get(path + suffix);
    assert.deepEqual([answer.status, answer.value.error], [403, 'platform_owner_required']);
  }
  const summary = await owner.get(path);
  assert.equal(summary.headers.get('cache-control'), 'no-store');
  assert.equal(summary.value.days[0].stamp, undefined);
  assert.equal(summary.value.days[0].day, day);
  assert.equal((await owner.read(path + '?state=CA&search=sample')).areas[0].id, 12);
  assert.deepEqual((await owner.read(path + '?state=WA')).areas, []);
  const bounds = path + '?x=0&y=12&width=1&height=1';
  assert.deepEqual(await owner.read(bounds), [[12]]);
  assert.deepEqual(await owner.read(bounds + '&from=2026-12-21&to=' + day), [
    [12, [0, 0, 0], [1, 1, 1]],
  ]);
  assert.deepEqual(await owner.read(path + '?x=0&y=12&width=2&height=1'), [[12], [16396]]);
  assert.equal((await owner.get(path + '?x=0&y=0&width=65&height=1')).status, 400);
  assert.equal((await owner.get(path + '?x=16383&y=0&width=2&height=1')).status, 400);
  assert.deepEqual(await owner.read(path + '?find=samp&number=103&near=Test'), [
    { name: 'Sample St, Test City', id: 12 },
  ]);
  assert.deepEqual(await owner.read(path + '?find=sample&number=300'), []);
  const tile = await f.raw(path + '?tile=12', undefined, owner.headers);
  assert.equal(tile.headers.get('cache-control'), 'no-store');
  assert.deepEqual(JSON.parse(gunzipSync(await tile.arrayBuffer()).toString()), {
    roofs: ['selected'],
  });
  assert.equal((await owner.get(path + '?tile=-1')).status, 400);
  assert.equal((await owner.get(path + '?tile=14')).status, 404);
  publish([]);
  for (const suffix of ['', '?tile=12', '?state=CA', '?x=0&y=12&width=1&height=1', '?find=Sam'])
    assert.equal((await owner.get(path + suffix)).status, 503);

  // An absent edition on both sides cannot establish a shared publication.
  writeFileSync(
    join(shared, 'current.json'),
    JSON.stringify({ base, version, bounds: active.bounds }),
  );
  f.database('data/preview/route-maps/history.sqlite', (db) => {
    db.prepare('UPDATE days SET report = ? WHERE day = ?').run(
      JSON.stringify({ day, shared: version, base }),
      day,
    );
  });
  assert.equal((await owner.get(path + '?tile=12')).status, 503);
});
