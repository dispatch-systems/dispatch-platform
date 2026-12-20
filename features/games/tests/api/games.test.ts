import test from 'node:test';
import assert from 'node:assert/strict';
import { demo, fixture } from '../../../../core/shell/tests/support/support.js';
import type { Wordy } from '../../api/generated/Wordy.js';
import type { GamesLibrary } from '../../api/generated/GamesLibrary.js';

/** A server with the owner looking at Northline, and a member there no role lets play. */
async function setup() {
  const f = await fixture();
  const owner = await f.client();
  const north = owner.session.dsps.find((d: { name: string }) => d.name === 'Northline Logistics');
  const view: string = (await owner.select(north.id)).token;
  const member = await f.client(demo.member);
  await member.select(north.id);
  return { f, owner, member, view };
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
