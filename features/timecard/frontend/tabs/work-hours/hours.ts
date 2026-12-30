import type { WorkDriver } from '../../../api/index.js';
import { punchTime } from '../../timecard-format.js';

export const limit = 60 * 60;
export interface Plan {
  group: number | null;
  starts: Record<string, number>;
}

export const orders = {
  risk: 'Risk first',
  total: '7-day hours',
  due: 'Clock out by',
  start: 'Clock in',
  capacity: 'Max today',
  name: 'Driver A–Z',
};
export type Order = keyof typeof orders;
export type Sort = { key: Order; descending: boolean };

export function duration(minutes: number | null) {
  if (minutes === null) return '—';
  const hours = Math.floor(minutes / 60);
  const rest = minutes % 60;
  if (!hours) return rest + 'm';
  return hours + 'h' + (rest ? ' ' + String(rest).padStart(2, '0') + 'm' : '');
}
export function inputTime(minutes: number) {
  return (
    String(Math.floor(minutes / 60) % 24).padStart(2, '0') +
    ':' +
    String(minutes % 60).padStart(2, '0')
  );
}
export function clock(minutes: number | null) {
  if (minutes === null) return '—';
  return (
    punchTime(inputTime(minutes)) + (minutes >= 1440 ? ' +' + Math.floor(minutes / 1440) + 'd' : '')
  );
}

// No future break credit. The last real IN DAY wins over all local plans, including
// when the rest of the timecard needs review. Completed segments already exclude meals.
export function project(driver: WorkDriver, plan: Plan, nowMinute: number) {
  const scheduled = driver.assignment === 'working';
  const override = plan.starts[driver.id] ?? (scheduled ? plan.group : null);
  const start = driver.clockIn ?? override ?? driver.shiftStart;
  const planned = driver.clockIn === null && override !== null;
  const active = driver.runningSince !== null;
  const done = driver.clockOut !== null;
  const prior = driver.days
    .slice(0, 6)
    .reduce<number | null>((sum, m) => (sum === null || m === null ? null : sum + m), 0);
  const closed = driver.days[6];
  const elapsed = driver.runningSince === null ? 0 : Math.max(0, nowMinute - driver.runningSince);
  const worked = closed == null ? null : closed + elapsed;
  const total = prior === null || worked === null || driver.issue ? null : prior + worked;
  const remaining = total === null ? null : limit - total;
  const capacity = total === null || prior === null ? null : Math.max(0, limit - prior);
  const blocked = remaining !== null && remaining <= 0;
  const due =
    capacity === null || blocked || done || start === null
      ? null
      : driver.clockIn === null
        ? start + capacity
        : driver.deadline;
  const shortfall =
    due === null || driver.shiftEnd === null ? 0 : Math.max(0, driver.shiftEnd - due);
  const rank = total === null ? 3 : blocked ? 0 : shortfall > 0 ? 1 : 2;
  return {
    driver,
    scheduled,
    start,
    planned,
    active,
    done,
    prior,
    worked,
    total,
    remaining,
    capacity,
    blocked,
    due,
    shortfall,
    rank,
  };
}
export type Projection = ReturnType<typeof project>;

export function compare(a: Projection, b: Projection, sort: Sort) {
  const { key, descending } = sort;
  const name = () =>
    a.driver.name.localeCompare(b.driver.name) || a.driver.id.localeCompare(b.driver.id);
  if (key === 'risk')
    return (
      a.rank - b.rank ||
      (b.total ?? 0) - (a.total ?? 0) ||
      (a.due ?? Infinity) - (b.due ?? Infinity) ||
      name()
    );
  const direction = descending ? -1 : 1;
  if (key === 'name') return direction * name();
  const x = a[key],
    y = b[key];
  if (x === null || y === null) return Number(x === null) - Number(y === null) || name();
  return (x - y) * direction || name();
}
