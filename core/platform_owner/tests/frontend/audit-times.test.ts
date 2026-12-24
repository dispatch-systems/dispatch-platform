import test from 'node:test';
import assert from 'node:assert/strict';
import { dayLabel } from '../../frontend/audit/times.js';

test('the audit log names today and yesterday by the calendar, on the days the clocks change too', (t) => {
  const zone = 'America/Chicago';
  // Half past midnight after a day of 23 hours, then half past eleven at night on one of 25.
  t.mock.timers.enable({ apis: ['Date'], now: new Date('2026-03-09T00:30:00-05:00') });
  assert.equal(dayLabel('2026-03-09T00:10:00-05:00', zone), 'Today');
  assert.equal(dayLabel('2026-03-08T12:00:00-05:00', zone), 'Yesterday');
  assert.equal(dayLabel('2026-03-07T12:00:00-06:00', zone), 'Saturday, Mar 7');
  t.mock.timers.setTime(new Date('2026-11-01T23:30:00-06:00').getTime());
  assert.equal(dayLabel('2026-11-01T00:10:00-05:00', zone), 'Today');
  assert.equal(dayLabel('2026-10-31T12:00:00-05:00', zone), 'Yesterday');
});
