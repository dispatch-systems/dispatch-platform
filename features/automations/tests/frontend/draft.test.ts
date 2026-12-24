import test from 'node:test';
import assert from 'node:assert/strict';
import type { Automation, AutomationsOverview, Template } from '../../api/index.js';
import { changed, inputOf, missing, openDraft, type Draft } from '../../frontend/draft.js';

const template: Template = {
  id: 'shift_reminder',
  name: 'Shift reminder',
  group: 'Schedules',
  covers: 'tomorrow',
  sendAt: '18:00',
  weekday: 4,
  message: 'Hi {first_name}',
  words: [],
  sample: 'Hi Aisha',
};
const overview: AutomationsOverview = {
  automations: [],
  templates: [template],
  phones: [{ id: 'desk', name: 'Desk', number: '+15550100001', online: true, mayText: true }],
  workspaces: [{ id: 'team', name: 'Northline', members: [] }],
  mayChat: true,
};
const opened = openDraft(template, undefined, overview);
const { delivery } = opened.options;
const options = (patch: Partial<Draft['options']>) => ({
  options: { ...opened.options, ...patch },
});

test('every setting put otherwise is a change', () => {
  const edits: Record<string, Partial<Draft>> = {
    enabled: { enabled: true },
    manual: { manual: true },
    time: { time: '19:15' },
    backups: { backups: true },
    message: { message: 'Hello' },
    'a space after the message': { message: opened.message + ' ' },
    weekday: options({ weekday: 0 }),
    names: options({ names: true }),
    daysOff: options({ daysOff: true }),
    overrides: options({ overrides: [{ code: 'ana', delivery }] }),
    method: options({ delivery: { ...delivery, method: 'slack' } }),
    team: options({ delivery: { ...delivery, team: '' } }),
    sender: options({ delivery: { ...delivery, sender: 'Dispatch' } }),
    phone: options({ delivery: { ...delivery, phone: '' } }),
  };
  assert.ok(!changed(structuredClone(opened), opened));
  for (const [name, edit] of Object.entries(edits)) {
    assert.ok(changed({ ...opened, ...edit }, opened), name);
  }
});

test('one only run by hand saves no time and off, and neither kept meanwhile is a change', () => {
  const manual = { ...opened, manual: true };
  const kept = { ...manual, enabled: true, time: '19:15' };
  assert.deepEqual(inputOf(kept), inputOf(manual));
  assert.equal(inputOf(kept).sendAt, '');
  assert.equal(inputOf(kept).enabled, false);
  assert.ok(!changed(kept, manual));
});

test('an automation saved with no time opens as manual, at its template’s time if scheduled', () => {
  const automation: Automation = {
    id: 'a1',
    template: template.id,
    name: template.name,
    enabled: false,
    sendAt: '',
    backups: true,
    phone: '',
    options: { ...opened.options, weekday: 1 },
    message: 'Saved',
    nextAt: null,
    last: null,
  };
  const draft = openDraft(template, automation, overview);
  assert.equal(draft.manual, true);
  assert.equal(draft.time, '18:00');
  assert.equal(draft.message, 'Saved');
  assert.equal(draft.options.weekday, 1);
  // A phone taken away since is not chosen again for it.
  assert.equal(draft.options.delivery.phone, '');
});

test('a draft needs a message, and a sender only once it sends', () => {
  const gone = { ...delivery, phone: 'gone' };
  const unsent = { ...opened, ...options({ delivery: gone }) };
  const own = { ...opened, ...options({ overrides: [{ code: 'ana', delivery: gone }] }) };
  assert.deepEqual(missing(opened, overview), { message: false, sender: undefined });
  assert.equal(missing({ ...opened, message: ' ' }, overview).message, true);
  assert.equal(missing(unsent, overview).sender, undefined);
  assert.equal(missing({ ...unsent, enabled: true }, overview).sender, 'Delivery');
  assert.equal(missing({ ...unsent, manual: true }, overview).sender, 'Delivery');
  assert.equal(missing({ ...own, enabled: true }, overview).sender, 'Drivers');
});
