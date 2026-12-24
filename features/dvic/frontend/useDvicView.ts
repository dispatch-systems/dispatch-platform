import { useEffect, useLayoutEffect, useState } from 'react';
import type { DspView } from '../../../core/accounts/api/index.js';
import type { DvicStatus } from '../api/index.js';
import { summaryUrl } from '../api/client.js';
import { view as admittedToken } from '../../../core/shell/frontend/runtime/api.js';
import {
  readUpdateState,
  useUpdateState,
} from '../../../core/shell/frontend/runtime/navigation-state.js';
import { dataCache } from '../../../core/shell/frontend/runtime/data-cache.js';
import { hasFeature } from '../../../core/shell/frontend/runtime/features.js';
import { can } from '../../../core/shell/frontend/runtime/permissions.js';
import {
  dspHash,
  hashQuery,
  replaceHashQuery,
  useHashQuery,
} from '../../../core/shell/frontend/runtime/navigation.js';
import { usePageTabs } from '../../../core/shell/frontend/runtime/PageTabs.js';
import { useSettled } from '../../../core/shell/frontend/runtime/useSettled.js';
import { localDate } from '../../../core/shell/frontend/lib/day.js';
import { performancePolicy } from '../../../core/shell/frontend/lib/performance-policy.js';
import {
  chosenView,
  earliestDay,
  linkedChoice,
  linkedDay,
  searchedFor,
  type DvicChoice,
} from './chosen-view.js';
import { weekStart, type VehicleClass } from './dvic.js';

// Each view is a tab the platform switches on its own; the page has at least one while on.
const views = [
  ['day', 'Day', 'dvic.day'],
  ['week', 'Week', 'dvic.week'],
] as const;

/** What `useDvicView` keeps, read before the page is drawn. */
const keptChoice = (hash: string): DvicChoice => ({
  tab: readUpdateState<'day' | 'week'>('dvic-tab', 'day', hash),
  week: readUpdateState<string | undefined>('dvic-week', undefined, hash),
  day: readUpdateState<string | undefined>('dvic-day', undefined, hash),
  query: readUpdateState('dvic-query', '', hash),
  vehicles: readUpdateState<VehicleClass>('dvic-vehicles', '', hash),
  page: readUpdateState('dvic-week-page', 0, hash),
});

let committed = false;
/** A committed module and a complete selected week can render before the next paint. */
export function isDvicPageReady(view: DspView) {
  if (
    !committed ||
    admittedToken !== view.token ||
    !can(view, 'dvic.view') ||
    !views.some(([, , feature]) => hasFeature(view, feature))
  )
    return false;
  const status = dataCache.peek('/api/dsp/dvic/status').data as DvicStatus | undefined;
  if (status === undefined) return false;
  const { start, end, query, vehicles, page } = chosenView(
    linkedDay(hashQuery()),
    keptChoice(dspHash(view.dsp.id, 'dvic')),
    status,
    localDate(view.dsp.timezone),
  );
  return (
    dataCache.peek(summaryUrl(start, end, searchedFor(query), vehicles, page)).data !== undefined
  );
}

/** What the page shows, from its address and what was picked on it, and each way to pick. */
export function useDvicView(view: DspView, status: DvicStatus | undefined) {
  useLayoutEffect(() => {
    committed = true;
  }, []);
  // A link to a day shows it at once, then becomes the page's own choice, as if picked here.
  const [linked, setLinked] = useHashQuery(linkedDay);
  const [keptTab, setTab] = useUpdateState<'day' | 'week'>('dvic-tab', 'day');
  const [keptWeek, setWeek] = useUpdateState<string | undefined>('dvic-week', undefined);
  const [keptDay, setDay] = useUpdateState<string | undefined>('dvic-day', undefined);
  const [keptQuery, setQuery] = useUpdateState('dvic-query', '');
  const [keptVehicles, setVehicles] = useUpdateState<VehicleClass>('dvic-vehicles', '');
  const [keptPage, setPage] = useUpdateState('dvic-week-page', 0);
  const [selected, setSelected] = useState<string>();
  const today = localDate(view.dsp.timezone);
  const chosen = chosenView(
    linked,
    {
      tab: keptTab,
      week: keptWeek,
      day: keptDay,
      query: keptQuery,
      vehicles: keptVehicles,
      page: keptPage,
    },
    status,
    today,
  );
  const shownViews = views.filter(([, , feature]) => hasFeature(view, feature));
  const tab = shownViews.some(([id]) => id === chosen.tab)
    ? chosen.tab
    : (shownViews[0]?.[0] ?? chosen.tab);
  const tabs = usePageTabs(
    'dvic',
    shownViews.map(([id, label]) => [id, label]),
  );
  const search = searchedFor(useSettled(chosen.query, performancePolicy.employeeSearchDelayMs));
  useEffect(() => {
    if (!linked) return;
    const choice = linkedChoice(linked);
    setTab(choice.tab);
    setWeek(choice.week);
    setDay(choice.day);
    setQuery(choice.query);
    setVehicles(choice.vehicles);
    setPage(choice.page);
    setSelected(undefined);
    replaceHashQuery({});
    setLinked(undefined);
  }, [linked, setLinked, setTab, setWeek, setDay, setQuery, setVehicles, setPage]);
  const selectWeek = (date: string, day?: string) => {
    if (date < earliestDay || date > today) return;
    setWeek(weekStart(date));
    setDay(day);
    setSelected(undefined);
    setPage(0);
  };
  const selectDay = (date: string) => {
    setDay(date);
    setSelected(undefined);
  };
  const changeQuery = (value: string) => {
    setQuery(value);
    setPage(0);
  };
  const changeVehicles = (value: VehicleClass) => {
    setVehicles(value);
    setPage(0);
  };
  return {
    ...chosen,
    today,
    tab,
    tabs,
    setTab,
    search,
    setPage,
    selected,
    setSelected,
    selectWeek,
    selectDay,
    changeQuery,
    changeVehicles,
  };
}
