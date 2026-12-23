import test from 'node:test';
import assert from 'node:assert/strict';
import { demo, fixture, until } from '../../../core/shell/tests/support/support.js';

test('a stopping server answers whoever waits on a change, and stops', async (t) => {
  const f = await fixture();
  t.after(f.close);
  const owner = await f.client();
  const north = owner.session.dsps.find((d: { name: string }) => d.name === 'Northline Logistics');
  await owner.select(north.id);
  const pairing = await owner.post('/api/dsp/communications/phones/pairing');
  const at = f.at(demo.memberDsp);
  const paired = await f.request(
    '/api/communications/phone/pair',
    { code: pairing.value.code, number: '', model: 'Pixel 8a', version: '1.4.0' },
    at,
  );
  const key = { ...at, authorization: `Bearer ${paired.value.key}` };
  // It says the app it runs as it begins to wait, so once that's listed its request is in.
  const outbox = f.request(
    '/api/communications/phone/outbox?version=1.4.1&versionCode=20',
    undefined,
    key,
  );
  await until(async () => {
    const { phones } = await owner.read('/api/dsp/communications/phones');
    const row = phones.find((p: { id: string }) => p.id === paired.value.phone.id);
    return row.appVersion === '1.4.1';
  });

  const progress = await owner.read('/api/dsp/collection-updates?after=');
  const stock = await owner.read('/api/dsp/uniforms/updates');
  const written = await owner.read('/api/dsp/communications/updates?after=-1&typing=-1');
  const waiting = {
    outbox,
    progress: owner.get(`/api/dsp/collection-updates?after=${progress.revision}`),
    stock: owner.get(`/api/dsp/uniforms/updates?after=${stock.revision}`),
    written: owner.get(
      `/api/dsp/communications/updates?after=${written.revision}&typing=${written.typing.version}`,
    ),
  };
  // Theirs hold every connection the owner had open, so this one's is made after them all.
  await owner.read('/api/dsp/uniforms');

  // Each waits for longer than the fixture gives a server to stop.
  await f.stop();
  assert.equal((await waiting.outbox).status, 200);
  assert.deepEqual((await waiting.outbox).value.texts, []);
  assert.deepEqual((await waiting.progress).value, { revision: progress.revision, changes: [] });
  assert.equal((await waiting.stock).value.revision, stock.revision);
  assert.equal((await waiting.written).value.revision, written.revision);
});
