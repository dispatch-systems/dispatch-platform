import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { createHmac } from 'node:crypto';
import { demo, fixture, prepare } from '../../../../core/shell/tests/support/support.js';
import type { HubTicket } from '../../api/generated/HubTicket.js';
import type { HubToday } from '../../api/generated/HubToday.js';
import { hubEnv } from '../support/hub.js';

const HUB = 'https://games.example.test';
const TICKET = '/api/dsp/games/ticket';

async function setup(env: Record<string, string>) {
  const f = await fixture({ env });
  const owner = await f.client();
  const north = owner.session.dsps.find((d: { name: string }) => d.name === 'Northline Logistics');
  await owner.select(north.id);
  const member = await f.client(demo.member);
  await member.select(north.id);
  const site = await (await f.raw('/api/site', undefined, f.at())).json();
  const page = await f.raw('/api/site', undefined, f.at());
  return { f, owner, member, north, site, rules: page.headers.get('content-security-policy')! };
}
/** What a ticket says, once its signature is the hub's secret's. */
function read({ ticket }: HubTicket) {
  const [payload, signature] = ticket.split('.');
  const { DISPATCH_DEV_GAMES_HUB_SECRET: secret } = hubEnv(HUB);
  assert.equal(
    signature,
    createHmac('sha256', secret).update(`ticket.${payload}`).digest('base64url'),
  );
  const { id, at, ...who } = JSON.parse(Buffer.from(payload!, 'base64url').toString());
  assert.match(id, /^[0-9a-f]{32}$/);
  assert.ok(Math.abs(Date.now() - at) < 60_000);
  return who;
}

test('without a hub nothing of it is served, named or allowed', async (t) => {
  const { f, owner, site, rules } = await setup({});
  t.after(f.close);
  assert.ok(!('pageSources' in site));
  assert.doesNotMatch(rules, /frame-src/);
  assert.equal((await owner.get('/api/dsp/games/today')).status, 404);
  assert.equal((await owner.post(TICKET, {})).status, 404);
  assert.equal((await owner.post('/api/platform/games/ticket', {})).status, 404);
});

test("with one, a ticket names whoever is there: the DSP's member, or the platform owner as its administrator", async (t) => {
  const { f, owner, member, north, site, rules } = await setup(hubEnv(HUB));
  t.after(f.close);
  assert.deepEqual(site.pageSources, { 'games.hub': HUB });
  assert.match(rules, /(^|; )frame-src 'self' https:\/\/games\.example\.test;/);

  assert.deepEqual(read((await owner.post('/api/platform/games/ticket', {})).value), {
    kind: 'admin',
  });
  assert.deepEqual(read((await owner.post(TICKET, {})).value), { kind: 'admin' });

  // The member's role doesn't let them play until it does.
  assert.equal((await member.post(TICKET, {})).status, 403);
  assert.equal((await member.get('/api/dsp/games/today')).status, 403);
  assert.equal((await member.post('/api/platform/games/ticket', {})).status, 403);
  const role = await owner.post('/api/dsp/roles', { name: 'Player', permissions: ['games.play'] });
  const members = (await owner.get('/api/dsp/members')).value;
  const row = members.find((m: { email: string }) => m.email === demo.member);
  await owner.post(`/api/dsp/members/${row.id}`, { role: role.value.id });
  await member.select(north.id);
  await owner.select(north.id);
  const theirs = {
    kind: 'member',
    dsp: north.id,
    member: row.userId,
    first: 'Jordan',
    last: 'E',
    owner: false,
    email: null,
  };
  assert.deepEqual(read((await member.post(TICKET, {})).value), theirs);

  const today: HubToday = await member.read('/api/dsp/games/today');
  assert.ok(today.games.length > 0);
  assert.ok(today.games.every((game) => game.cover.startsWith('data:image/')));

  // Linked to that member, the platform owner is them in their DSP, and nobody else's.
  const linked = await owner.post('/api/auth/security/link/add', {
    dspId: north.id,
    email: demo.member,
    password: demo.password,
  });
  assert.equal(linked.status, 200, linked.body);
  await owner.select(north.id);
  assert.deepEqual(read((await owner.post(TICKET, {})).value), theirs);
  const summit = owner.session.dsps.find((d: { name: string }) => d.name === 'Summit Delivery');
  await owner.select(summit.id);
  assert.deepEqual(read((await owner.post(TICKET, {})).value), { kind: 'admin' });
});

test("a server whose hub isn't an address alone refuses to start, naming the setting and not its value", async (t) => {
  const f = await prepare();
  t.after(f.cleanup);
  for (const origin of [`${HUB}/`, 'http://games.example.test', 'http://localhost:0']) {
    const result = spawnSync(f.binary, ['serve'], {
      env: { ...f.env, ...hubEnv(origin) },
      encoding: 'utf8',
      timeout: 30000,
    });
    const output = `${result.stdout}${result.stderr}`;
    assert.notEqual(result.status, 0, output);
    assert.match(output, /feature_env_invalid/);
    assert.match(output, /DISPATCH_DEV_GAMES_HUB_ORIGIN/);
    assert.ok(!output.includes(origin));
  }
});
