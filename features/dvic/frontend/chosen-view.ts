import type { DvicStatus } from '../api/index.js';
import { latestCollected, weekDays, weekStart, type VehicleClass } from './dvic.js';

/** The first day the page can show. */
export const earliestDay = '2000-01-02';

/** What someone picked on the page, kept as they come and go. */
export type DvicChoice = {
  tab: 'day' | 'week';
  week: string | undefined;
  day: string | undefined;
  query: string;
  vehicles: VehicleClass;
  page: number;
};

/** The day a link opens the page on (`?day=`), as Home's Latest DVIC does. */
export const linkedDay = (query: URLSearchParams) => {
  const day = query.get('day');
  // Only a real day the page can show, one a mistyped link can't break it with.
  return day &&
    day >= earliestDay &&
    Date.parse(day + 'T12:00:00Z') &&
    new Date(day + 'T12:00:00Z').toISOString().startsWith(day)
    ? day
    : undefined;
};

/** What a link to a day picks: that day on the Day tab, unfiltered. */
export const linkedChoice = (day: string): DvicChoice => ({
  tab: 'day',
  week: weekStart(day),
  day,
  query: '',
  vehicles: '',
  page: 0,
});

/** The words the inspections are searched for. */
export const searchedFor = (query: string) => query.trim().toLowerCase();

/** What the page shows: a linked day over what was kept, in a week and on a day that can show. */
export function chosenView(
  linked: string | undefined,
  kept: DvicChoice,
  status: DvicStatus | undefined,
  today: string,
) {
  const { tab, week, day, query, vehicles, page } = linked ? linkedChoice(linked) : kept;
  const latestDate = latestCollected(status, today);
  const start =
    week && week >= earliestDay && week <= today ? week : weekStart(latestDate ?? today);
  const days = weekDays(start);
  const end = days[6]!;
  return {
    tab,
    query,
    vehicles,
    page,
    latestDate,
    start,
    end,
    days,
    // The latest collected day in this week, else the last day that has happened.
    day:
      day && day >= start && day <= end && day <= today
        ? day
        : latestDate && latestDate >= start && latestDate <= end
          ? latestDate
          : ([...days].reverse().find((date) => date <= today) ?? start),
  };
}
