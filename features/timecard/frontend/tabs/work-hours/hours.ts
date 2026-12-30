import type { WorkDriver, WorkHours } from '../../../api/index.js';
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

export type ClockChanges = WorkHours['clockChanges'];

export function uniqueTime(minute: number, changes: ClockChanges) {
  return !changes.some(
    ([before, after]) => minute >= Math.min(before, after) && minute < Math.max(before, after),
  );
}

// The station clock can jump while the driver works. A repeated deadline alone
// would not say which occurrence is safe, so withhold it for review.
export function plannedDeadline(start: number, remaining: number, changes: ClockChanges) {
  if (!uniqueTime(start, changes)) return null;
  let due = start + remaining;
  for (const [before, after] of changes) {
    if (start < before && due >= before) due += after - before;
  }
  return uniqueTime(due, changes) ? due : null;
}

export function shortBy(end: number | null, due: number | null, changes: ClockChanges) {
  if (end === null || due === null) return 0;
  // A schedule gives only a wall time, with no offset to resolve a repeated hour.
  if (!uniqueTime(end, changes)) return null;
  if (end <= due) return 0;
  let minutes = end - due;
  for (const [before, after] of changes) {
    if (due < before && end >= after) minutes -= after - before;
  }
  return Math.max(0, minutes);
}

// No future break credit. The last real IN DAY wins over all local plans, including
// when the rest of the timecard needs review. Completed segments already exclude meals.
export function project(
  driver: WorkDriver,
  plan: Plan,
  nowMinute: number,
  changes: ClockChanges = [],
) {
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
  let due = null;
  if (remaining !== null && !blocked && !done && start !== null) {
    if (driver.clockIn === null) due = plannedDeadline(start, remaining, changes);
    else if (driver.deadline !== null && uniqueTime(driver.deadline, changes))
      due = driver.deadline;
  }
  const shortfall = shortBy(driver.shiftEnd, due, changes);
  const uncertain = !done && !blocked && start !== null && due === null;
  const rank = total === null ? 3 : blocked ? 0 : shortfall !== 0 || uncertain ? 1 : 2;
  return {
    driver,
    changes,
    uncertain,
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
