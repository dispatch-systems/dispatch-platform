import { addDays } from '../../../core/shell/frontend/lib/calendar.js';
import { localDate } from '../../../core/shell/frontend/lib/day.js';

export function validPaycomDate(value: string, today: string) {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(value) || value < '2000-01-01' || value > today) return false;
  try {
    return addDays(value, 0) === value;
  } catch {
    return false;
  }
}

const paycomDateKey = (dspId: string) => `dispatch:paycom-date:${dspId}`;

/** The past day chosen in this tab, if any. Today is never kept, as tomorrow it would be yesterday. */
export function keptPaycomDate(dspId: string, today: string) {
  try {
    const saved = sessionStorage.getItem(paycomDateKey(dspId));
    if (saved && validPaycomDate(saved, today) && saved < today) return saved;
    // Tabs open since before today stopped being kept may still hold it.
    if (saved) sessionStorage.removeItem(paycomDateKey(dspId));
  } catch {
    // Navigation still works with restricted browser storage.
  }
  return undefined;
}

export function keepPaycomDate(dspId: string, day: string | undefined) {
  try {
    if (day) sessionStorage.setItem(paycomDateKey(dspId), day);
    else sessionStorage.removeItem(paycomDateKey(dspId));
  } catch {
    // The shared in-memory selection remains available across tabs.
  }
}

export function selectedPaycomDate(dspId: string, timezone: string) {
  const today = localDate(timezone);
  return keptPaycomDate(dspId, today) ?? today;
}
