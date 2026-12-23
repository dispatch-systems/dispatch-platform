import test from 'node:test';
import assert from 'node:assert/strict';
import { demo, fixture } from '../../../core/shell/tests/support/support.js';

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
  const reported = await f.request(
    '/api/communications/phone/texts',
    {
      texts: [
        {
          clientId: 'mms-1',
          direction: 'in',
          number: '4255550143',
          body: 'Defect',
          at: Date.now(),
          files: [{ name: 'defect.mp4', mime: 'video/mp4', size: 4, onPhone: true }],
        },
      ],
    },
    key,
  );
  const [video] = reported.value.texts[0].files;
  const outbox = () => f.request('/api/communications/phone/outbox', undefined, key);
  // Played, and handed to its phone, which never sends it: both go on waiting.
  const played = owner.post(`/api/dsp/communications/texts/files/${video}/fetch`);
  assert.deepEqual((await outbox()).value.wanted, [video]);

  const progress = await owner.read('/api/dsp/collection-updates?after=');
  const stock = await owner.read('/api/dsp/uniforms/updates');
  const written = await owner.read('/api/dsp/communications/updates?after=-1&typing=-1');
  const waiting = {
    outbox: outbox(),
    played,
    progress: owner.get(`/api/dsp/collection-updates?after=${progress.revision}`),
    stock: owner.get(`/api/dsp/uniforms/updates?after=${stock.revision}`),
    written: owner.get(
      `/api/dsp/communications/updates?after=${written.revision}&typing=${written.typing.version}`,
    ),
  };
  // Answered over a connection made after theirs, so theirs are in.
  await owner.read('/api/dsp/uniforms');

  // Each waits for longer than the fixture gives a server to stop.
  await f.stop();
  assert.equal((await waiting.outbox).status, 200);
  assert.deepEqual((await waiting.outbox).value.texts, []);
  assert.deepEqual((await waiting.played).value, { kept: false });
  assert.deepEqual((await waiting.progress).value, { revision: progress.revision, changes: [] });
  assert.equal((await waiting.stock).value.revision, stock.revision);
  assert.equal((await waiting.written).value.revision, written.revision);
});
