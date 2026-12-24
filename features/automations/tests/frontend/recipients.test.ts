import test from 'node:test';
import assert from 'node:assert/strict';
import type { AutomationsOverview, Destination, PreviewPerson } from '../../api/index.js';
import { available, reach, recipients } from '../../frontend/recipients.js';

const overview: AutomationsOverview = {
  automations: [],
  templates: [],
  phones: [
    { id: 'desk', name: 'Desk', number: '+15550100001', online: true, mayText: true },
    { id: 'spare', name: 'Spare', number: '+15550100002', online: false, mayText: false },
  ],
  workspaces: [{ id: 'team', name: 'Northline', members: [] }],
  mayChat: true,
};
const slack: Destination = {
  method: 'slack',
  team: 'team',
  sender: 'Scheduling',
  phone: '',
  number: '',
  account: '',
};
const sms: Destination = { ...slack, method: 'sms', team: '', sender: '', phone: 'desk' };
const fallback: Destination = { ...slack, method: 'fallback', phone: 'desk' };

const account = (id: string, team = 'team') => ({ id, label: id, team });
const ana: PreviewPerson = {
  revision: 'r1',
  name: 'Ana Diaz',
  code: 'ana',
  photo: null,
  start: '10:20 AM',
  hasNumber: true,
  numberIssue: null,
  blockedNumbers: { old: 'shared_number' },
  numbers: [{ id: 'cell', label: '•• 0003', team: '' }],
  accounts: [account('U1')],
  shifts: 1,
  text: 'Hi Ana',
};
const unmatched = { ...ana, accounts: [account('U9', 'elsewhere')] };
const twice = { ...ana, accounts: [account('U1'), account('U2')] };

test('someone is reached the way their delivery says, or skipped for the reason they can’t be', () => {
  const cases: [string, Destination, PreviewPerson, string][] = [
    ['by Slack', slack, ana, 'slack'],
    ['by text', sms, ana, 'sms'],
    ['by Slack before a text', fallback, ana, 'slack'],
    ['by text without an account', fallback, unmatched, 'fallback'],
    ['at the account chosen of two', { ...slack, account: 'U2' }, twice, 'slack'],
    ['nothing to say', sms, { ...ana, text: ' \n' }, 'empty_message'],
    ['as long as a message may be', sms, { ...ana, text: '😀'.repeat(1000) }, 'sms'],
    ['longer than that', sms, { ...ana, text: '😀'.repeat(1001) }, 'too_long'],
    ['no name to send as', { ...slack, sender: ' ' }, ana, 'no_sender'],
    ['workspace gone', { ...slack, team: 'gone' }, ana, 'no_workspace'],
    ['no account', slack, unmatched, 'no_account'],
    ['two accounts, never a text instead', fallback, twice, 'choose_account'],
    ['chosen account gone, the same', { ...fallback, account: 'U3' }, ana, 'no_account'],
    ['phone gone', { ...sms, phone: 'gone' }, ana, 'no_sender'],
    ['no number', sms, { ...ana, numbers: [] }, 'no_number'],
    [
      'number withheld',
      sms,
      { ...ana, numbers: [], numberIssue: 'invalid_number' },
      'invalid_number',
    ],
    ['chosen number now shared', { ...sms, number: 'old' }, ana, 'shared_number'],
    ['chosen number gone', { ...sms, number: 'gone' }, ana, 'number_changed'],
  ];
  for (const [name, delivery, person, expected] of cases) {
    const { channel, skipped } = reach(delivery, person, overview);
    assert.equal(channel ?? skipped, expected, name);
  }
});

test('a delivery is available once everything it may send from is connected', () => {
  assert.ok(available(slack, overview));
  assert.ok(available(sms, overview));
  assert.ok(available(fallback, overview));
  assert.ok(!available({ ...slack, sender: ' ' }, overview));
  assert.ok(!available({ ...fallback, team: 'gone' }, overview));
  assert.ok(!available({ ...fallback, phone: 'gone' }, overview));
});

test('a driver’s own delivery stands in for the automation’s, and a phone offline matters only to a text', () => {
  const ben = { ...ana, name: 'Ben Cole', code: 'ben' };
  const options = {
    weekday: 0,
    names: false,
    daysOff: false,
    delivery: { ...fallback, phone: 'spare' },
    overrides: [{ code: 'ben', delivery: { ...sms, phone: 'spare' } }],
  };
  const rows = recipients([ana, ben, { ...ben, numbers: [] }], options, overview);
  assert.deepEqual(
    rows.map(({ custom, channel, offline, source, mayTest }) => ({
      custom,
      channel,
      offline,
      source,
      mayTest,
    })),
    [
      { custom: false, channel: 'slack', offline: false, source: 'Northline', mayTest: true },
      { custom: true, channel: 'sms', offline: true, source: '+15550100002', mayTest: false },
      { custom: true, channel: null, offline: false, source: '+15550100002', mayTest: false },
    ],
  );
});
