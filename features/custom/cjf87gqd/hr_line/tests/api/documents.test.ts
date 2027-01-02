import assert from 'node:assert/strict';
import test from 'node:test';
import { collectNow } from '../../../../../../core/collection/tests/support/collect.js';
import { fixture } from '../../../../../../core/shell/tests/support/support.js';
import { hrLine, paired, withHrLine } from '../support/line.js';

test('Only a shown HR Line can send a writeup, independently of Dispatch Phone', async (t) => {
  const f = await fixture();
  t.after(f.close);
  const owner = await f.client();
  const north = await withHrLine(owner);
  const switches = `/api/platform/dsps/${north.id}/features`;
  const off = await owner.post(switches, { feature: 'communications', enabled: false });
  assert.equal(off.status, 200, off.body);
  await owner.select(north.id);
  const changed = await owner.post('/api/dsp/profile', {
    name: 'Northline Logistics',
    abbreviation: 'NLL',
    stationCode: 'TST1',
    timezone: 'America/Los_Angeles',
  });
  assert.equal(changed.status, 200, changed.body);
  await owner.select(north.id);
  const mock = await owner.post('/api/dsp/connections/cortex', {
    username: 'fixture@example.test',
    password: 'fixture-password',
  });
  assert.equal(mock.value.status, 'ready');
  await collectNow(owner, 'associates', 'notice-roster');
  await paired(f, owner, hrLine, '(206) 555-0111');
  const history = await owner.read('/api/dsp/conduct/writeups?status=waiting');
  const notice = history.writeups.find(
    (w: { personName: string }) => w.personName === 'Alex Parker',
  );
  const path = `/api/dsp/conduct/writeups/${notice.id}/electronic`;
  const panel = await owner.read(path);
  const phone = panel.choices.find((d: { sender: string }) => d.sender.includes('0111'));
  assert.ok(phone);
  const send = {
    revision: panel.revision,
    version: panel.version,
    action: 'send',
    destination: phone.id,
    request: 'document-request-with-hr-line',
  };
  for (const visibility of ['hidden', 'beta', 'shown']) {
    const updated = await owner.post(`${switches}/visibility`, {
      feature: 'cjf87gqd_hr_line',
      visibility,
    });
    assert.equal(updated.status, 200, updated.body);
    await owner.select(north.id);
    const current = await owner.read(path);
    const visible = current.choices.some((d: { id: string }) => d.id === phone.id);
    assert.equal(visible, visibility === 'shown');
    const sent = await owner.post(path, send);
    if (visibility === 'shown') {
      assert.equal(sent.status, 200, sent.body);
      assert.equal((await owner.read(path)).active.destination, phone.id);
    } else {
      assert.equal(sent.status, 409, sent.body);
      assert.equal(sent.value.error, 'conduct_unavailable');
      assert.equal((await owner.read(path)).active, null);
    }
  }
});
