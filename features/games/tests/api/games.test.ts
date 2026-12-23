import type { Huey } from '../../api/generated/Huey.js';
import test from 'node:test';
import assert from 'node:assert/strict';
import { demo, fixture } from '../../../../core/shell/tests/support/support.js';
import type { PinCity } from '../../api/generated/PinCity.js';
import type { Slice } from '../../api/generated/Slice.js';
import type { Wordy } from '../../api/generated/Wordy.js';
import type { GamesLibrary } from '../../api/generated/GamesLibrary.js';
import type { GameLeaderboard } from '../../api/generated/GameLeaderboard.js';

/** A server with the owner looking at Northline, and a member there no role lets play. */
async function setup() {
  const f = await fixture();
  const owner = await f.client();
  const north = owner.session.dsps.find((d: { name: string }) => d.name === 'Northline Logistics');
  const view: string = (await owner.select(north.id)).token;
  const member = await f.client(demo.member);
  await member.select(north.id);
  return { f, owner, member, north, view };
}

test("a game's page answers a member who may play, under rules of its own that only its own address may frame", async (t) => {
  const { f, owner, member, view } = await setup();
  t.after(f.close);
  const library: GamesLibrary = await owner.read('/api/dsp/games');
  const wordy = library.games.find((game) => game.id === 'wordy')!;
  const page = `/api/dsp/games/frames/${wordy.id}`;
  // A frame's request carries the session alone: its address names the view.
  const { 'x-dispatch-view': _, ...framed } = owner.headers;
  const named = `${page}?view=${encodeURIComponent(view)}`;

  const answer = await f.raw(`${named}&theme=dark`, undefined, framed);
  const html = await answer.text();
  assert.equal(answer.status, 200, html);
  assert.match(answer.headers.get('content-type')!, /^text\/html/);
  assert.match(html, /<html lang="en" data-theme="dark">/);
  assert.match(html, /<script type="module" src="\/assets\/frame-games-[a-z-]+\.js">/);
  assert.equal(answer.headers.get('x-frame-options'), 'SAMEORIGIN');
  const rules = answer.headers.get('content-security-policy')!;
  assert.match(rules, /(^|; )script-src 'self';/);
  assert.match(rules, /(^|; )frame-ancestors 'self'(;|$)/);

  // Nothing else may be framed, a game's own routes included.
  const today = await owner.get(`/api/dsp/games/${wordy.id}/today`);
  assert.equal(today.status, 200, today.body);
  assert.equal(today.headers.get('x-frame-options'), 'DENY');
  assert.match(today.headers.get('content-security-policy')!, /frame-ancestors 'none'/);

  // Not without a view, a session, the permission, or for a game there isn't.
  assert.equal((await f.request(page, undefined, framed)).status, 403);
  assert.equal((await f.request(named, undefined, f.at())).status, 401);
  assert.equal((await member.get(page)).status, 403);
  assert.equal((await member.get('/api/dsp/games')).status, 403);
  const unknown = `/api/dsp/games/frames/nothing?view=${encodeURIComponent(view)}`;
  assert.equal((await f.request(unknown, undefined, framed)).status, 404);
});

test('a guess is kept for the day when it is a word, and refused otherwise', async (t) => {
  const { f, owner, member } = await setup();
  t.after(f.close);
  const guess = '/api/dsp/games/wordy/guess';
  const { day }: Wordy = await owner.read('/api/dsp/games/wordy/today');
  const refused = await owner.post(guess, { word: 'zzzzz', day, turn: 0 });
  assert.equal(refused.status, 422, refused.body);
  assert.equal(refused.value.error, 'not_a_word');
  assert.equal((await owner.post(guess, { word: 'toolong', day, turn: 0 })).status, 400);
  assert.equal((await owner.post(guess, { word: 'crane' })).status, 400);
  assert.equal((await member.post(guess, { word: 'crane', day, turn: 0 })).status, 403);

  const played = await owner.post(guess, { word: 'crane', day, turn: 0 });
  assert.equal(played.status, 200, played.body);
  const today: Wordy = await owner.read('/api/dsp/games/wordy/today');
  assert.deepEqual(today, played.value);
  assert.deepEqual(
    today.guesses.map((each) => [each.word, each.marks.length]),
    [['crane', 5]],
  );
});

test('a member is told a game is new to them once, whichever screen asks first', async (t) => {
  const { f, owner, member } = await setup();
  t.after(f.close);
  const introduced = '/api/dsp/games/introduced';
  const wordy = async () => {
    const library: GamesLibrary = await owner.read('/api/dsp/games');
    return library.games.find((game) => game.id === 'wordy')!;
  };
  assert.equal((await wordy()).introduced, false);

  // Two screens open the game at once: one is told it is their first time.
  const asked = await Promise.all([
    owner.post(introduced, { game: 'wordy' }),
    owner.post(introduced, { game: 'wordy' }),
  ]);
  assert.deepEqual(asked.map((answer) => answer.value.first).sort(), [false, true]);
  assert.equal((await wordy()).introduced, true);

  assert.equal((await owner.post(introduced, { game: 'nothing' })).status, 400);
  assert.equal((await member.post(introduced, { game: 'wordy' })).status, 403);
});

test("Wordy's leaderboard shows those who may play a player's name, DSP and score, until their account is removed", async (t) => {
  const { f, owner, member, north } = await setup();
  t.after(f.close);
  const board = '/api/dsp/games/wordy/leaderboard';
  const all = `${board}?period=all&scope=all`;
  assert.equal((await member.get(all)).status, 403);
  assert.equal((await owner.get(`${board}?period=week&scope=all`)).status, 400);
  assert.equal((await owner.get(`${board}?period=all`)).status, 400);
  const nothing = '/api/dsp/games/nothing/leaderboard?period=all&scope=all';
  assert.equal((await owner.get(nothing)).status, 404);

  const role = await owner.post('/api/dsp/roles', { name: 'Player', permissions: ['games.play'] });
  const members = (await owner.get('/api/dsp/members')).value;
  const memberId = members.find((m: { email: string }) => m.email === demo.member).id;
  await owner.post(`/api/dsp/members/${memberId}`, { role: role.value.id });
  // A change of role ends every view of the DSP, which each then opens anew.
  await member.select(north.id);
  await owner.select(north.id);

  // The member misses the day, with six words that are never a day's word.
  const guess = '/api/dsp/games/wordy/guess';
  const { day }: Wordy = await member.read('/api/dsp/games/wordy/today');
  for (const [turn, word] of ['aurei', 'aures', 'auric', 'auris', 'aurum', 'auxin'].entries()) {
    const played = await member.post(guess, { word, day, turn });
    assert.equal(played.status, 200, played.body);
  }
  const theirs = (at: GameLeaderboard) => at.rows.filter((row) => row.name === 'Jordan E.');
  for (const period of ['today', 'month', 'all']) {
    const shown: GameLeaderboard = await member.read(`${board}?period=${period}&scope=dsp`);
    assert.deepEqual(shown.mine, { streak: 1, bestStreak: 1, played: 1, points: 0 });
    // Nothing else of them is in a row: no email, and no ID of theirs or their DSP's.
    const { rank, ...row } = theirs(shown)[0]!;
    assert.deepEqual(row, { name: 'Jordan E.', dsp: 'nll', points: 0, streak: 1, you: true });
    assert.ok(rank >= 1, `${period}: ranked ${rank}`);
  }

  // A platform owner looking into the DSP sees them, and plays unranked.
  const unranked = await owner.post(guess, { word: 'aurei', day, turn: 0 });
  assert.equal(unranked.status, 200, unranked.body);
  const seen: GameLeaderboard = await owner.read(all);
  assert.equal(seen.mine.played, 1);
  assert.deepEqual(
    seen.rows.map((row) => row.you),
    seen.rows.map(() => false),
  );
  assert.equal(theirs(seen).length, 1);

  // Both sign-ins now see the member's completed game and the same ranked row.
  const linked = await owner.post('/api/auth/security/link/add', {
    dspId: north.id,
    email: demo.member,
    password: demo.password,
  });
  assert.equal(linked.status, 200, linked.body);
  await owner.select(north.id);
  const saved: Wordy = await owner.read('/api/dsp/games/wordy/today');
  assert.equal(saved.outcome, 'missed');
  assert.deepEqual(saved, await member.read('/api/dsp/games/wordy/today'));
  assert.equal(theirs(await owner.read(all))[0]?.you, true);

  await owner.post('/api/auth/security/link/remove');
  await owner.select(north.id);
  assert.equal((await owner.post(`/api/dsp/members/${memberId}`, { role: null })).status, 200);
  await owner.select(north.id);
  assert.deepEqual(theirs(await owner.read(all)), []);
});

test('Huey keeps one shared puzzle, reveals only guesses kept, and awards the completed palette once', async (t) => {
  const { f, owner, member, north } = await setup();
  t.after(f.close);
  const base = '/api/dsp/games/huey';
  const report = base + '/report';
  assert.equal((await member.post(report, { day: '2026-01-01', turn: 0 })).status, 403);
  const board = base + '/leaderboard?period=today&scope=dsp';
  const today = base + '/today';
  const guess = base + '/guess';
  assert.equal((await member.get(today)).status, 403);
  assert.equal((await member.get(board)).status, 403);
  assert.equal(
    (await member.post(guess, { day: '2026-01-01', turn: 0, hex: 'FF0000' })).status,
    403,
  );
  const role = await owner.post('/api/dsp/roles', { name: 'Player', permissions: ['games.play'] });
  const members = (await owner.get('/api/dsp/members')).value;
  const id = members.find((m: { email: string }) => m.email === demo.member).id;
  await owner.post('/api/dsp/members/' + id, { role: role.value.id });
  await member.select(north.id);
  await owner.select(north.id);
  const first: Huey = await member.read(today);
  const { day } = first;
  assert.ok(first.name);
  assert.ok(first.number > 0);
  assert.ok(first.resetsAt > Date.parse(day));
  assert.deepEqual(first, {
    day,
    number: first.number,
    resetsAt: first.resetsAt,
    result: null,
    name: first.name,
    rounds: [],
  });
  assert.deepEqual(await owner.read(today), first);
  const start = { day, turn: 0, hex: '12aaff' };
  assert.equal((await member.post(guess, { ...start, hex: 'XXXXXX' })).status, 400);
  assert.equal((await member.post(guess, { ...start, points: 100 })).status, 400);
  assert.equal((await member.post(guess, { ...start, day: '2000-01-01' })).status, 409);
  const replies = await Promise.all([member.post(guess, start), member.post(guess, start)]);
  assert.deepEqual(replies.map((r) => r.status).sort(), [200, 409]);
  const saved: Huey = await member.read(today);
  assert.deepEqual(saved, replies.find((r) => r.status === 200)!.value);
  assert.equal(saved.rounds[0]?.guess, '12AAFF');
  assert.equal(saved.rounds[0]?.name, first.name);
  const flag = { day, turn: 0 };
  assert.equal((await owner.post(report, flag)).status, 400);
  assert.equal((await member.post(report, { ...flag, turn: 1 })).status, 400);
  assert.equal((await member.post(report, { ...flag, hex: 'ABCDEF' })).status, 400);
  assert.equal((await member.post(report, flag)).status, 200);
  assert.equal((await member.post(report, flag)).status, 200);
  assert.equal(saved.rounds[0]?.reported, false);
  assert.deepEqual(await member.read(today), {
    ...saved,
    rounds: [{ ...saved.rounds[0], reported: true }],
  });
  assert.deepEqual(await owner.read(today), first);
  assert.equal(
    ((await member.read(board)) as GameLeaderboard).rows.some((r) => r.you),
    false,
  );
  let current = saved;
  for (let turn = 1; turn < 5; turn++) {
    const answer = await member.post(guess, { ...start, turn });
    assert.equal(answer.status, 200, answer.body);
    current = answer.value;
    assert.equal(current.rounds.length, turn + 1);
  }
  assert.equal(current.name, null);
  assert.equal(new Set(current.rounds.map((r) => r.target)).size, 5);
  assert.equal((await member.post(guess, { ...start, turn: 5 })).status, 409);
  const points = current.rounds.reduce((sum, r) => sum + r.points, 0);
  const ranked: GameLeaderboard = await member.read(board);
  assert.deepEqual(ranked.mine, { points, played: 1, streak: 1, bestStreak: 1 });
  assert.equal(ranked.rows.find((r) => r.you)?.points, points);
  assert.equal(current.number, first.number);
  assert.deepEqual(current.result, { rank: ranked.rows.find((r) => r.you)?.rank, streak: 1 });
  assert.deepEqual(await member.read(today), current);
  const wordy: GameLeaderboard = await member.read(
    '/api/dsp/games/wordy/leaderboard?period=all&scope=dsp',
  );
  assert.equal(wordy.mine.played, 0);
  assert.equal((await owner.post('/api/dsp/members/' + id, { role: null })).status, 200);
  await owner.select(north.id);
  const after: GameLeaderboard = await owner.read(board);
  assert.equal(
    after.rows.some((r) => r.name === 'Jordan E.'),
    false,
  );
});

test('Vault keeps a paid hint private and spends only one turn across competing tabs', async (t) => {
  const { f, owner, member } = await setup();
  t.after(f.close);
  const base = '/api/dsp/games/vault';
  const { day } = await owner.read(base + '/today');
  const body = { day, turn: 0 };
  assert.equal((await member.post(base + '/hint', body)).status, 403);
  assert.equal((await member.get(base + '/stats')).status, 403);
  assert.equal((await owner.post(base + '/guess', { ...body, code: '1213' })).status, 422);
  assert.equal((await owner.post(base + '/hint', { ...body, day: '2001-01-01' })).status, 409);
  const requests = await Promise.all([
    owner.post(base + '/hint', body),
    owner.post(base + '/hint', body),
  ]);
  assert.deepEqual(requests.map((r) => r.status).sort(), [200, 409]);
  const today = await owner.read(base + '/today');
  assert.equal(today.answer, null);
  assert.equal(today.hints.length, 1);
  assert.deepEqual(today.guesses, []);
  assert.deepEqual(today, requests.find((r) => r.status === 200)?.value);
  assert.equal((await owner.get(base + '/stats')).value.hints, 1);
});

test('Categories rejects invalid tiles and competing submissions without exposing the solution', async (t) => {
  const { f, owner, member } = await setup();
  t.after(f.close);
  const base = '/api/dsp/games/categories';
  const { day } = await owner.read(base + '/today');
  const guess = { day, turn: 0, tiles: [0, 1, 2, 3] };
  assert.equal((await member.get(base + '/today')).status, 403);
  assert.equal((await member.post(base + '/guess', guess)).status, 403);
  assert.equal((await member.get(base + '/stats')).status, 403);
  assert.equal((await member.get(base + '/leaderboard?period=today&scope=all')).status, 403);
  const post = (tiles: number[]) => owner.post(base + '/guess', { ...guess, tiles });
  assert.equal((await post([0, 1, 2])).status, 400);
  assert.equal((await post([1, 2, 3, 16])).status, 422);
  assert.equal((await post([1, 1, 2, 3])).status, 422);
  assert.equal((await owner.post(base + '/guess', { ...guess, day: '2000-01-01' })).status, 409);
  const answers = await Promise.all([post(guess.tiles), post([4, 5, 6, 7])]);
  assert.deepEqual(answers.map((a) => a.status).sort(), [200, 409]);
  const today = await owner.read(base + '/today');
  assert.equal(today.turn, 1);
  assert.equal(today.result, null);
  assert.equal(today.groups.length, 1 - today.mistakes);
  assert.deepEqual(today, answers.find((a) => a.status === 200)?.value);
});

test('Slice sends one shape at a time, refuses what is no cut of it, and keeps one of two sent at once', async (t) => {
  const { f, owner, member } = await setup();
  t.after(f.close);
  const base = '/api/dsp/games/slice';
  const start: Slice = await owner.read(base + '/today');
  // Across the middle, which every shape is centered on.
  const line = [
    [-100, 2000],
    [4100, 2000],
  ];
  const body = { day: start.day, turn: 0, line };
  assert.equal((await member.get(base + '/today')).status, 403);
  assert.equal((await member.post(base + '/cut', body)).status, 403);
  assert.equal((await member.get(base + '/leaderboard?period=today&scope=all')).status, 403);
  const post = (change: object) => owner.post(base + '/cut', { ...body, ...change });
  assert.equal((await post({ points: 100 })).status, 400);
  assert.equal((await post({ line: [[-100, 2000]] })).status, 400);
  assert.equal((await post({ line: [line[0], [4100.5, 2000]] })).status, 400);
  assert.equal((await post({ line: [line[0], [9000, 2000]] })).status, 400);
  assert.equal((await post({ day: '2000-01-01' })).status, 409);
  const missed = await post({
    line: [
      [0, 0],
      [4000, 0],
    ],
  });
  assert.equal(missed.status, 422);
  assert.equal(missed.value.error, 'missed_shape');
  assert.deepEqual(await owner.read(base + '/today'), start);

  const answers = await Promise.all([post({}), post({ line: [...line].reverse() })]);
  assert.deepEqual(answers.map((a) => a.status).sort(), [200, 409]);
  const kept: Slice = await owner.read(base + '/today');
  assert.deepEqual(kept, answers.find((a) => a.status === 200)?.value);
  assert.equal(kept.rounds.length, 1);
  assert.deepEqual(kept.rounds[0]?.shape, start.shape);
  assert.notDeepEqual(kept.shape, start.shape);
  assert.equal(kept.result, null);
});

test('Pin City says where a city is only once a pin for it is kept, and keeps one of two sent at once', async (t) => {
  const { f, owner, member } = await setup();
  t.after(f.close);
  const base = '/api/dsp/games/pin-city';
  const start: PinCity = await owner.read(base + '/today');
  assert.ok(start.ask);
  assert.deepEqual(Object.keys(start).sort(), [
    'ask',
    'day',
    'number',
    'resetsAt',
    'result',
    'rounds',
  ]);
  assert.deepEqual(start.rounds, []);
  const body = { day: start.day, turn: 0, pin: [4880, 3100] };
  assert.equal((await member.get(base + '/today')).status, 403);
  assert.equal((await member.post(base + '/pin', body)).status, 403);
  assert.equal((await member.get(base + '/leaderboard?period=today&scope=all')).status, 403);
  const post = (change: object) => owner.post(base + '/pin', { ...body, ...change });
  assert.equal((await post({ points: 100 })).status, 400);
  assert.equal((await post({ pin: [4880] })).status, 400);
  assert.equal((await post({ pin: [4880.5, 3100] })).status, 400);
  assert.equal((await post({ pin: [4880, 6161] })).status, 400);
  assert.equal((await post({ day: '2000-01-01' })).status, 409);
  assert.equal((await post({ turn: 1 })).status, 409);
  assert.deepEqual(await owner.read(base + '/today'), start);

  const answers = await Promise.all([post({}), post({ pin: [2000, 2000] })]);
  assert.deepEqual(answers.map((a) => a.status).sort(), [200, 409]);
  const kept: PinCity = await owner.read(base + '/today');
  assert.deepEqual(kept, answers.find((a) => a.status === 200)?.value);
  assert.equal(kept.rounds.length, 1);
  assert.ok(start.ask.startsWith(kept.rounds[0]!.city));
  assert.notEqual(kept.ask, start.ask);
  assert.equal(kept.result, null);
});
