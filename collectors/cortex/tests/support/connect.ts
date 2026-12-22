import assert from 'node:assert/strict';
import type { fixture } from '../../../../core/shell/tests/support/support.js';

type Client = Awaited<ReturnType<Awaited<ReturnType<typeof fixture>>['client']>>;

/**
 * Makes Northline Logistics ready to collect from the Cortex fixture, as `owner`: its
 * abbreviation and station, in `timezone` or else its own, then its Cortex connection. Answers
 * the DSP, which `owner` is left in.
 */
export async function connectCortex(owner: Client, timezone?: string) {
  const dsp = owner.session.dsps.find(
    (each: { name: string }) => each.name === 'Northline Logistics',
  );
  await owner.select(dsp.id);
  const profile = await owner.post('/api/dsp/profile', {
    name: dsp.name,
    abbreviation: 'NLL',
    stationCode: 'TST1',
    timezone: timezone ?? dsp.timezone,
  });
  assert.equal(profile.status, 200, profile.body);
  await owner.select(dsp.id);
  const connected = await owner.post('/api/dsp/connections/cortex', {
    username: 'fixture@example.test',
    password: 'fixture-password',
  });
  assert.equal(connected.value.status, 'ready', connected.body);
  return dsp as { id: string; name: string; timezone: string };
}
