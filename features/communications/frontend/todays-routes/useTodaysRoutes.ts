import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { Communications } from '../../api/index.js';
import { getTodaysRoutes, todaysRoutesUrl } from '../../api/client.js';
import { useData } from '../../../../core/shell/frontend/runtime/data-reads.js';
import type { Changed } from '../inbox/inbox.js';
import { routeGroups, routeRows, type TodaysRead } from './todays-routes.js';

// Today's Routes as live route data holds it, read while it shows: at once, again every
// `ROUTES_READ_MS` while the page is in view, as its live reads say nothing as they come, and
// again once an update changes a work conversation, the list is read afresh, or the list the page
// opens with turns out newer; and as the page comes back into view or the browser back online, a
// failed read tried again, as the dashboard's reads are.

/** How often Today's Routes is read again while it shows, for its drivers' progress: as often as
 * routes are read live at most. */
const ROUTES_READ_MS = 30_000;

/** Today's Routes while `shown`, as it last answered and when, and in its groups; why the latest
 * read failed, if it did; and reading it again. */
export function useTodaysRoutes(
  shown: boolean,
  caughtUp: boolean,
  changed: Changed,
  inbox?: Communications,
) {
  // An update changing a work conversation, or a fresh read of the list, reads it again: not one
  // from before it was shown, nor the page's first as it opens, with which it's read.
  const [generation, setGeneration] = useState(0);
  const seen = useRef<number>(undefined);
  useEffect(() => {
    const before = seen.current;
    seen.current = shown && caughtUp ? changed.at : undefined;
    if (before === undefined || before === changed.at) return;
    const { ids } = changed;
    const work =
      ids === 'all' ||
      ids.some((id) => inbox?.conversations.some((each) => each.id === id && each.kind === 'work'));
    if (work) setGeneration((n) => n + 1);
  }, [shown, caughtUp, changed, inbox]);
  const load = useCallback(
    async (signal: AbortSignal): Promise<TodaysRead> => ({
      value: await getTodaysRoutes(signal),
      at: performance.now(),
    }),
    [],
  );
  const { data, error, refresh } = useData<TodaysRead>(
    shown ? todaysRoutesUrl : '',
    ROUTES_READ_MS,
    String(generation),
    undefined,
    false,
    load,
  );
  const read = shown ? data : undefined;
  const routes = read?.value;
  // Asked for with the list as the page opens, it may miss a change the list has.
  const compared = useRef(false);
  useEffect(() => {
    if (compared.current || !caughtUp || !routes || !inbox) return;
    compared.current = true;
    if (routes.revision < inbox.revision) setGeneration((n) => n + 1);
  }, [caughtUp, routes, inbox]);
  // Grouped again only as Today's Routes or the list answers anew, not as the page draws again.
  const groups = useMemo(
    () => (routes && inbox ? routeGroups(routeRows(routes, inbox.conversations)) : []),
    [routes, inbox],
  );
  return { read, groups, error, refresh };
}
