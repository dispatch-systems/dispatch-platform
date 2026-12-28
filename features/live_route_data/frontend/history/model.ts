import type { Counts, Day, Info, Roof } from '../../api/history.js';
import boundaries from './states.json';

export const states = boundaries as unknown as Record<
  string,
  [string, string, [number, number, number?, number?]]
>;
export const codes = Object.keys(states).sort((a, b) => states[a]![0].localeCompare(states[b]![0]));
export const tabs = [
  ['coverage', 'Coverage'],
  ['changes', 'Changes'],
  ['buildings', 'Buildings'],
  ['gaps', 'Gaps'],
  ['history', 'History'],
  ['diagnostics', 'Diagnostics'],
  ['storage', 'Storage'],
];
export const labels = {
  direct: 'Copyable',
  number: 'No address match',
  boundary: 'Building boundary',
  missing: 'No number',
  conflict: 'Unresolved match',
};
export const amount = (n: number) => n.toLocaleString('en-US');
export const signed = (n: number) => (n === 0 ? '0' : (n > 0 ? '+' : '') + amount(n));
export const percent = (n: number, d: number) => (d ? ((100 * n) / d).toFixed(1) + '%' : '—');
export const date = (day: string) =>
  new Date(day + 'T12:00:00').toLocaleDateString('en-US', { month: 'short', day: 'numeric' });
export const tone = (n: number) => (n === 0 ? '' : n > 0 ? 'md-up' : 'md-down');
export function count(day: Day, code: string) {
  const rows = code ? (day.states[code] ? [day.states[code]] : []) : Object.values(day.states);
  const total: Counts = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
  for (const row of rows)
    row.forEach((n, i) => {
      total[i] = total[i]! + n;
    });
  const [n, copy, number, boundary, missing, conflict, gained, lost, corrected, added, removed] =
    total;
  return {
    n,
    copy,
    number,
    boundary,
    missing,
    conflict,
    gained,
    lost,
    corrected,
    added,
    removed,
    gap: n - copy,
    only: number - copy,
  };
}
export function compare(days: Day[], code: string, start: number, end: number) {
  const before = count(days[start]!, code);
  const after = count(days[end]!, code);
  let gained = 0,
    lost = 0,
    corrected = 0,
    added = 0,
    removed = 0;
  for (let i = start + 1; i <= end; i++) {
    const row = count(days[i]!, code);
    gained += row.gained;
    lost += row.lost;
    corrected += row.corrected;
    added += row.added;
    removed += row.removed;
  }
  const net = after.copy - before.copy;
  const pp =
    after.n && before.n ? 100 * (after.copy / after.n - before.copy / before.n) : undefined;
  return { ...after, before, gained, lost, corrected, added, removed, net, pp };
}
export type Comparison = ReturnType<typeof compare>;
export type Period = {
  days: Day[];
  code: string;
  start: number;
  end: number;
  select: (start: number, end: number) => void;
};
export function at(roof: Roof, day: string) {
  return roof[3].findLast((event) => event[0] <= day);
}
export function change(before?: Info | null, after?: Info | null) {
  if (!after) return before ? 'Removed' : '';
  if (!before) return 'New building';
  if ((before[0] === 'direct') !== (after[0] === 'direct'))
    return after[0] === 'direct' ? 'Gained' : 'Lost';
  if (before[2] && after[2] && before[2] !== after[2]) return 'Corrected';
  if (before[4] !== after[4] || before[1] !== after[1]) return 'Number changed';
  return before[0] !== after[0] ? 'Match changed' : 'Unchanged';
}
