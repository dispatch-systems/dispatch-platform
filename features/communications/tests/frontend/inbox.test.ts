import assert from 'node:assert/strict';
import test from 'node:test';
import { createElement } from 'react';
import { renderToString } from 'react-dom/server';
import type {
  Communications,
  CommunicationsWorkspace,
  Contact,
  Conversation,
  Elsewhere,
  Group,
  GroupChoice,
  Reachable,
} from '../../api/index.js';
import {
  nextWaiting,
  readsNext,
  rows,
  shownWorkspace,
  updated,
  waitingIn,
  withConversation,
  withOlder,
} from '../../frontend/inbox/inbox.js';
import { atPreviousDays, beforeToday, byDay, byState } from '../../frontend/inbox/headings.js';
import { SECTIONS, type Section } from '../../frontend/inbox/sections.js';
import { useSections } from '../../frontend/page/useSections.js';
import { elsewhereNow } from '../../frontend/conversations/elsewhere.js';
import { groupName, recipients, type Pick } from '../../frontend/slack/groups/groups.js';
import { dayOf, letter, waited } from '../../frontend/shared/format.js';
import { marked } from '../../frontend/shared/marked.js';

/** A conversation, waiting since `since` or answered, its latest message written at `at`, listed
 * under the group `group`, if any. */
const conversation = (
  id: string,
  at: number | null,
  since: number | null = null,
  group: string | null = null,
): Conversation => ({
  id,
  kind: 'slack',
  teamId: 'T0FIXTURE1',
  number: null,
  driverId: null,
  contact: false,
  added: false,
  blocked: false,
  with: { userId: `U${id}`, name: id, code: null, role: null, title: null, photo: null },
  state: since === null ? 'responded' : 'waiting',
  waitingSince: since,
  lastAt: at,
  last: null,
  matched: [],
  groupId: group,
});
/** A group, waiting since `since` or answered, last written in at `at`. */
const group = (id: string, at: number, since: number | null = null): Group => ({
  id,
  name: id,
  people: 2,
  faces: [],
  teamIds: ['T0FIXTURE1'],
  state: since === null ? 'responded' : 'waiting',
  waitingSince: since,
  lastAt: at,
  last: null,
});
/** A number's conversation by text, as `conversation`'s. */
const texts = (id: string, at: number, since: number | null = null): Conversation => ({
  ...conversation(id, at, since),
  kind: 'number',
  teamId: null,
  number: '+14255550199',
  with: { userId: null, name: id, code: null, role: null, title: null, photo: null },
});
/** A driver's work conversation, as `texts`'s. */
const work = (id: string, at: number, since: number | null = null): Conversation => ({
  ...texts(id, at, since),
  kind: 'work',
});
/** A workspace, Communications working there or not. */
const workspace = (teamId: string, on = true): CommunicationsWorkspace => ({
  teamId,
  name: teamId,
  on,
  chatLink: '',
  needsUpdate: false,
  logo: null,
});
const ids = (inbox: Communications, section: Section = 'slack') =>
  rows(inbox, section).map((each) => each.row.id);

test('an update that changes nothing the list shows leaves the list itself, so the page draws nothing again', () => {
  const phone = { id: 'phone', name: 'Dispatch', online: true, lastSeenAt: 900, cantSend: false };
  // What every update brings as it is now.
  const now = {
    revision: 1,
    waiting: 1,
    workspaces: [],
    texting: true,
    routes: true,
    phones: [phone],
    typing: { version: 4, writing: [] },
  };
  const inbox: Communications = {
    ...now,
    conversations: [conversation('a', 300, 100)],
    groups: [group('g1', 800)],
    more: false,
    moreTexts: false,
    moreWork: false,
  };
  const idle = { ...now, reset: false, conversations: [], groups: [] };
  // The wait ended with nothing new, and the phone checked in again meanwhile.
  assert.equal(updated(inbox, idle), inbox);
  assert.equal(updated(inbox, { ...idle, phones: [{ ...phone, lastSeenAt: 950 }] }), inbox);
  // Each thing an update brings changes the list: someone writing, the phone going offline and
  // since when, how many wait, a conversation.
  for (const brought of [
    { typing: { version: 5, writing: [] } },
    { phones: [{ ...phone, online: false }] },
    { waiting: 2 },
    { routes: false },
    { revision: 2 },
    { conversations: [conversation('a', 300, 100)] },
    { groups: [group('g1', 800)] },
  ]) {
    const next = updated(inbox, { ...idle, ...brought });
    assert.notEqual(next, inbox);
    assert.deepEqual(next, { ...inbox, ...brought });
  }
  const offline = { ...inbox, phones: [{ ...phone, online: false }] };
  const later = [{ ...phone, online: false, lastSeenAt: 950 }];
  assert.deepEqual(updated(offline, { ...idle, phones: later }).phones, later);
});

test('each section’s list keeps the server’s order as it changes, with the phones and Today’s Routes as each update brings them, and leaves its older answered ones to be read in turn; Recents lists its own and Today’s Routes’, never Slack’s, the latest written in first, down to where the first of the two to stop stops', () => {
  const inbox: Communications = {
    revision: 1,
    waiting: 2,
    conversations: [
      conversation('a', 300, 100),
      conversation('b', 400, 200),
      conversation('c', 900),
      conversation('d', 500),
      texts('n0', 600),
      work('w0', 700),
      work('w1', 550),
    ],
    groups: [group('g1', 800)],
    more: true,
    moreTexts: true,
    moreWork: false,
    workspaces: [],
    texting: true,
    routes: false,
    phones: [],
    typing: { version: 0, writing: [] },
  };
  // The phone went offline, and live route data began.
  const offline = {
    id: 'phone',
    name: 'Dispatch',
    online: false,
    lastSeenAt: 900,
    cantSend: false,
  };
  const next = updated(inbox, {
    revision: 2,
    reset: false,
    waiting: 3,
    typing: { version: 0, writing: [] },
    workspaces: [],
    texting: true,
    routes: true,
    phones: [offline],
    conversations: [
      // Waiting longest, it comes first.
      conversation('e', 60, 50),
      // Answered again, it stays first of the answered.
      conversation('c', 1000),
      // Done, it goes among the answered by when it was last written in.
      conversation('b', 600),
      // Older than the last listed while older ones are left: read with them.
      conversation('f', 100),
      // Opened, with nothing written yet.
      conversation('g', null),
      // Listed under a group, the group's row stands for it.
      conversation('y', 80, 70, 'g2'),
    ],
    // A group waits among the conversations by its longest wait.
    groups: [group('g2', 80, 70)],
  });
  assert.deepEqual(ids(next), ['e', 'g2', 'a', 'c', 'g1', 'b', 'd']);
  assert.deepEqual([next.revision, next.routes, next.phones], [2, true, [offline]]);
  // Recents (Messaging's ID) lists none of Slack's, and stops at its own last text: the work
  // conversation written in before it goes until its texts are read.
  assert.deepEqual(ids(next, 'messaging'), ['w0', 'n0']);
  assert.equal(readsNext(next, 'messaging'), 'messaging');
  // Read in turn, older ones come after the last, each once, groups among them; one that came in
  // since they were asked for, waiting now, stays as it came.
  const older = withOlder(
    next,
    {
      conversations: [
        conversation('d', 500),
        conversation('e', 200),
        conversation('f', 100),
        conversation('h', 50),
      ],
      groups: [group('g0', 300), group('g2', 70)],
      more: false,
    },
    'slack',
  );
  assert.deepEqual(ids(older), ['e', 'g2', 'a', 'c', 'g1', 'b', 'd', 'g0', 'f', 'h']);
  assert.equal(older.more, false);
  // Texts go on from their own last answered, whatever Slack's has read; Recents counts those
  // waiting by text, and Slack those in it, those under a group too.
  const texted = updated(older, {
    ...older,
    reset: false,
    conversations: [texts('n1', 950, 940), texts('n2', 20)],
    groups: [],
  });
  assert.deepEqual(ids(texted, 'messaging'), ['n1', 'w0', 'n0']);
  assert.deepEqual(waitingIn(texted), { messaging: 1, routes: 0, slack: 3 });
  const read = withOlder(
    texted,
    { conversations: [texts('n2', 20)], groups: [], more: false },
    'messaging',
  );
  assert.deepEqual(ids(read, 'messaging'), ['n1', 'w0', 'n0', 'w1', 'n2']);
  assert.equal(readsNext(read, 'messaging'), undefined);
  assert.deepEqual(ids(read), ids(older));
});

test('a DSP with Slack alone has no Recents, which lists none of Slack’s: it shows once the DSP has a phone, route data or a text kept, and while it has no workspace', () => {
  const phone = { id: 'phone', name: 'Dispatch', online: true, lastSeenAt: 900, cantSend: false };
  const slackAlone: Communications = {
    revision: 1,
    waiting: 0,
    conversations: [conversation('a', 300)],
    groups: [group('g1', 800)],
    more: false,
    moreTexts: false,
    moreWork: false,
    workspaces: [workspace('T0FIXTURE1')],
    texting: true,
    routes: false,
    phones: [],
    typing: { version: 0, writing: [] },
  };
  const sections = (inbox: Communications) =>
    SECTIONS.filter((each) => each.offered(inbox)).map((each) => each.id);
  assert.deepEqual(sections(slackAlone), ['slack']);
  assert.deepEqual(sections({ ...slackAlone, phones: [phone] }), ['messaging', 'slack']);
  assert.deepEqual(sections({ ...slackAlone, routes: true }), ['messaging', 'routes', 'slack']);
  // A phone since unpaired, its texts are still the DSP's to read.
  const kept = [...slackAlone.conversations, texts('n0', 600)];
  assert.deepEqual(sections({ ...slackAlone, conversations: kept }), ['messaging', 'slack']);
  assert.deepEqual(sections({ ...slackAlone, workspaces: [] }), ['messaging']);

  // With none chosen, the page opens on the first with conversations as its list is read, not as
  // it was kept, and stays there.
  const paired = { ...slackAlone, phones: [phone] };
  const shown: Section[] = [];
  const Page = () => {
    const { sectionsOf } = useSections('dsp', 'dsp', 'user');
    const reads = [sectionsOf(slackAlone, false), sectionsOf(paired, false)];
    reads.push(sectionsOf({ ...paired, conversations: kept }, true), sectionsOf(paired, true));
    shown.push(...reads.map(({ section }) => section));
    return null;
  };
  renderToString(createElement(Page));
  assert.deepEqual(shown, ['slack', 'slack', 'messaging', 'messaging']);
});

test('Recents keeps the days before today, the DSP’s, under Previous days: hidden but for what’s open, then every one as they’re shown; whoever waits stays above them', () => {
  const timeZone = 'America/Los_Angeles';
  // 11:58 PM on Friday, November 6, there.
  const now = Date.parse('2026-11-07T07:58:00Z');
  const listed = [
    // Written in at 12:01 AM by a phone whose clock is a little ahead.
    conversation('ahead', Date.parse('2026-11-07T08:01:00Z')),
    conversation('this morning', Date.parse('2026-11-06T14:00:00Z')),
    // Written in at 11:58 PM on Thursday, there, and still waiting.
    conversation('late', Date.parse('2026-11-06T07:58:00Z'), Date.parse('2026-11-06T07:58:00Z')),
    conversation('thursday', Date.parse('2026-11-05T20:00:00Z')),
    conversation('open', Date.parse('2026-11-04T20:00:00Z')),
    conversation('wednesday', Date.parse('2026-11-04T19:00:00Z')),
  ].map((row) => ({ kind: 'conversation' as const, row }));
  const split = (rows: typeof listed, shown: boolean) => {
    const { current, previous, any } = atPreviousDays(
      byState(rows, 1, (answered) => byDay(answered, { timeZone, now })),
      dayOf(now, timeZone),
      shown,
      'open',
    );
    const ids = (headed: typeof current) =>
      headed.map(({ key, rows }) => [key, rows.map(({ row }) => row.id)]);
    return { current: ids(current), previous: ids(previous), any };
  };
  const above = [
    ['waiting', ['late']],
    ['2026-11-07', ['ahead']],
    ['2026-11-06', ['this morning']],
  ];
  assert.deepEqual(split(listed, false), {
    current: above,
    previous: [['2026-11-04', ['open']]],
    any: true,
  });
  assert.deepEqual(split(listed, true), {
    current: above,
    previous: [
      ['2026-11-05', ['thursday']],
      ['2026-11-04', ['open', 'wednesday']],
    ],
    any: true,
  });
  // With nothing before today, there's nothing to show.
  assert.deepEqual(split(listed.slice(0, 3), false), { current: above, previous: [], any: false });
  // What the page opens first, side by side, is none of those it hides.
  assert.deepEqual(
    listed.filter(({ row }) => beforeToday(row, { timeZone, now })).map(({ row }) => row.id),
    ['thursday', 'open', 'wednesday'],
  );
});

test('Next waiting opens the one waiting longest of the section shown, but the one open, wherever the list has it, and nothing once no other waits', () => {
  const inbox: Communications = {
    revision: 1,
    waiting: 5,
    conversations: [
      conversation('slack-latest', 900, 700),
      conversation('slack-longest', 400, 100),
      texts('text-latest', 850, 300),
      texts('text-longest', 800, 150),
      texts('answered', 950),
    ],
    groups: [group('group', 600, 200)],
    more: false,
    moreTexts: false,
    moreWork: false,
    workspaces: [],
    texting: true,
    routes: false,
    phones: [],
    typing: { version: 0, writing: [] },
  };
  const next = (section: Section, open?: string) => nextWaiting(rows(inbox, section), open)?.row.id;
  // Recents lists the latest written in first; Next waiting goes by how long each has waited.
  assert.equal(ids(inbox, 'messaging')[0], 'answered');
  assert.equal(next('messaging', 'answered'), 'text-longest');
  assert.equal(next('messaging', 'text-longest'), 'text-latest');
  // Slack's lists its own and the groups alone.
  assert.equal(next('slack', 'slack-longest'), 'group');
  // Of rows where only the one open waits, there's none.
  const [answered, latest] = rows(inbox, 'messaging');
  assert.equal(nextWaiting([answered!, latest!], 'text-latest'), undefined);
});

test('a send’s answer shows as the server had it, unless an update brought the conversation written in since', () => {
  const inbox: Communications = {
    revision: 1,
    waiting: 1,
    conversations: [conversation('a', 300, 300), conversation('b', 200)],
    groups: [],
    more: false,
    moreTexts: false,
    moreWork: false,
    workspaces: [],
    texting: false,
    routes: false,
    phones: [],
    typing: { version: 0, writing: [] },
  };
  // Answered as it waited: the server's answer, Responded.
  const answered = withConversation(inbox, conversation('a', 400));
  assert.equal(rows(answered, 'slack')[0]?.row.state, 'responded');
  // Their next message came while the answer went: it waits, as the update has it.
  const again = updated(answered, {
    ...answered,
    reset: false,
    conversations: [conversation('a', 500, 500)],
    groups: [],
  });
  const late = withConversation(again, conversation('a', 400));
  assert.deepEqual(
    late.conversations.find((each) => each.id === 'a'),
    conversation('a', 500, 500),
  );
});

test('a conversation’s chips follow the list as it changes: a dot while each other waits, one started since by whom it’s with', () => {
  const chip = (kind: Elsewhere['kind'], conversationId: string | null): Elsewhere => ({
    kind,
    conversationId,
    waiting: false,
    number: kind === 'number' ? '+14255550199' : null,
    driverId: null,
    teamId: kind === 'slack' ? 'T0FIXTURE1' : null,
    userId: kind === 'slack' ? 'Us1' : null,
    hidden: false,
  });
  // As read with the work conversation open: their Messaging one answered, no Slack one yet.
  const read = [chip('work', 'w1'), chip('number', 'n1'), chip('slack', null)];
  const waits = (listed: Conversation[]) =>
    elsewhereNow(read, listed).map((each) => [each.conversationId, each.waiting]);
  assert.deepEqual(waits([]), [
    ['w1', false],
    ['n1', false],
    [null, false],
  ]);
  // A text comes in Messaging, and they write first in Slack.
  assert.deepEqual(waits([texts('n1', 600, 590), conversation('s1', 700, 650)]), [
    ['w1', false],
    ['n1', true],
    ['s1', true],
  ]);
  // Both answered elsewhere, neither waits.
  assert.deepEqual(waits([texts('n1', 800), conversation('s1', 900)]), [
    ['w1', false],
    ['n1', false],
    ['s1', false],
  ]);
});

test('picks go to each person once: groups narrowed by the workspaces picked, someone by name always', () => {
  const person = (key: string, ...teams: string[]): Reachable => ({
    key,
    person: { userId: `U${key}`, name: key, code: key, role: null, title: null, photo: null },
    members: teams.map((teamId) => ({ teamId, userId: `U${key}` })),
  });
  const people = [person('ana', 'T1'), person('bo', 'T2'), person('cy', 'T1', 'T2')];
  const choice = (kind: GroupChoice['kind'], keys: string[], teamId: string | null = null) => ({
    kind: 'group' as const,
    key: `${kind}:${teamId}`,
    choice: { kind, waveAt: null, role: null, teamId, people: keys },
  });
  const drivers = choice('role', ['ana', 'bo', 'cy']);
  const second = choice('workspace', ['bo', 'cy'], 'T2');
  const everyone = choice('everyone', ['ana', 'bo', 'cy']);
  const sent = (...picks: Pick[]) =>
    recipients(picks, people).map(({ teamId, userId }) => `${teamId}:${userId}`);
  assert.deepEqual(sent(drivers), ['T1:Uana', 'T2:Ubo', 'T1:Ucy']);
  // A workspace narrows the others to it, by the account there; alone, it's everyone there.
  assert.deepEqual(sent(drivers, second), ['T2:Ubo', 'T2:Ucy']);
  assert.deepEqual(sent(second), ['T2:Ubo', 'T2:Ucy']);
  assert.deepEqual(sent(everyone, drivers), ['T1:Uana', 'T2:Ubo', 'T1:Ucy']);
  // Someone by name goes as picked, once.
  const contact = { teamId: 'T2', person: { userId: 'Ucy', code: 'cy' } } as Contact;
  const byName: Pick = { kind: 'person', key: 'cy', contact };
  assert.deepEqual(sent(choice('role', ['ana', 'cy']), byName), ['T1:Uana', 'T2:Ucy']);
  assert.deepEqual(sent(), []);
});

test('a group is named for what was picked', () => {
  const named = (pick: Pick) => pick.key;
  const person = (name: string): Pick => ({
    kind: 'person',
    key: name,
    contact: { person: { name } } as Contact,
  });
  const wave: Pick = { kind: 'group', key: '9:20 AM wave', choice: {} as GroupChoice };
  assert.equal(groupName([wave], named), '9:20 AM wave');
  assert.equal(groupName([person('Andre Thompson')], named), 'Andre Thompson');
  assert.equal(groupName([wave, person('Andre Thompson')], named), '9:20 AM wave and Andre');
  const five = ['Andre T', 'Carlos M', 'Tyler N', 'Dustin H', 'Anna S'].map(person);
  assert.equal(groupName(five, named), 'Andre, Carlos and 3 others');
});

test('the letters that matched are marked by the runs the server counts, UTF-16 code units', () => {
  const runs = (name: string, matched: [number, number][]) =>
    marked(name, matched).map(({ text, mark }) => (mark ? `[${text}]` : text));
  assert.deepEqual(
    runs('Jamal Williams', [
      [0, 4],
      [6, 10],
    ]),
    ['[Jama]', 'l ', '[Will]', 'iams'],
  );
  // A letter beyond the first plane counts two.
  assert.deepEqual(
    runs('𝒥o Núñez', [
      [0, 3],
      [4, 6],
    ]),
    ['[𝒥o]', ' ', '[Nú]', 'ñez'],
  );
});

test('a wait reads in plain words, in full aloud, and turns amber at 15 minutes and red at 30', () => {
  const minutes = (count: number) => waited(0, count * 60_000);
  assert.deepEqual(minutes(1), { label: '1 min', spoken: '1 minute', tone: '' });
  assert.deepEqual(minutes(14), { label: '14 min', spoken: '14 minutes', tone: '' });
  assert.deepEqual(minutes(15), { label: '15 min', spoken: '15 minutes', tone: 'slow' });
  assert.deepEqual(minutes(30), { label: '30 min', spoken: '30 minutes', tone: 'late' });
  assert.deepEqual(minutes(125), { label: '2 hr', spoken: '2 hours', tone: 'late' });
  assert.deepEqual(minutes(24 * 60), { label: '1 day', spoken: '1 day', tone: 'late' });
  assert.deepEqual(minutes(3 * 24 * 60 + 5), { label: '3 days', spoken: '3 days', tone: 'late' });
});

test('the workspace chosen is shown while it is one of two or more where it works, else every one', () => {
  const both = [workspace('T1'), workspace('T2')];
  assert.equal(shownWorkspace('T2', both), 'T2');
  assert.equal(shownWorkspace(undefined, both), undefined);
  // Disconnected, switched off there, or the only one left.
  assert.equal(shownWorkspace('T3', both), undefined);
  assert.equal(shownWorkspace('T2', [workspace('T1'), workspace('T2', false)]), undefined);
  assert.equal(shownWorkspace('T2', [workspace('T2'), workspace('T3', false)]), undefined);
});

test('a contact is listed under their name’s first letter', () => {
  assert.deepEqual(['Ana Silva', 'émile Roy', 'Øyvind Berg', '2nd Shift', ' kevin'].map(letter), [
    'A',
    'E',
    'Ø',
    '#',
    'K',
  ]);
});
