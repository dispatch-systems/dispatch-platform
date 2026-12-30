import { WindowRows } from './WindowRows.js';
import {
  memo,
  useCallback,
  useLayoutEffect,
  useMemo,
  useRef,
  type ReactNode,
  useSyncExternalStore,
} from 'react';
import { ChevronRight } from 'lucide-react';
import { SearchInput } from '../../../core/shell/frontend/ui/index.js';
import type { LiveStop } from '../api/index.js';
import type { HoverStore } from './hover.js';
import {
  nextStop,
  stopIssueTags,
  stopLocations,
  stopState,
  stopTabs,
  visibleStops,
  type Clock,
  type StopTab,
} from './model.js';

import { StopDetails, pkgCount, stopTime } from './StopDetails.js';

type Props = {
  stops: LiveStop[];
  selected?: LiveStop;
  loadingStopId?: string;
  focusLoc?: string;
  onHoverLoc: (key?: string) => void;
  children: ReactNode;
  lockedLoc?: string;
  onSelectLoc: (key?: string) => void;
  tab: StopTab;
  search: string;
  filter: (tab: StopTab, query: string) => void;
  select: (s?: LiveStop) => void;
  hover: HoverStore;
  time: Clock;
};

const StopRow = memo(function StopRow({
  row: s,
  active,
  next,
  anchor,
  time,
  hover,
  select,
}: {
  row: LiveStop;
  active: boolean;
  next: boolean;
  anchor: boolean;
} & Pick<Props, 'time' | 'hover' | 'select'>) {
  const hot = useSyncExternalStore(
    useCallback((cb) => hover.subscribeKey(s.id, cb), [hover, s.id]),
    () => hover.get() === s.id,
  );
  const state = stopState(s);
  const issueTags = useMemo(() => (state === 'issue' ? stopIssueTags(s) : []), [s, state]);
  const loc = useMemo(() => stopLocations(s), [s]);
  const at = stopTime(s);
  const heading =
    (s.address || 'Stop ' + s.number) + (loc.multiLocation ? ` (+${loc.groups.length - 1})` : '');
  return (
    <div
      className="lr-stop"
      data-row={s.id}
      data-active={active}
      data-highlight={hot}
      data-anchor={anchor || undefined}
    >
      <button
        className="lr-stop-row"
        onClick={() => select(s)}
        onPointerEnter={() => hover.set(s.id)}
        onPointerLeave={() => hover.clear(s.id)}
      >
        <span className="lr-face" data-state={state} data-next={next || undefined}>
          {s.number}
        </span>
        <span className="lr-grow">
          <b>{heading}</b>
          <small className="lr-stop-sub">
            {issueTags.length > 0 && (
              <>
                {issueTags.map((tag) => (
                  <span key={tag.code} className="lr-issue-tag" title={tag.full}>
                    {tag.code}
                  </span>
                ))}
                <span>·</span>
              </>
            )}
            <span>
              {next && (
                <>
                  <strong>Next</strong> ·{' '}
                </>
              )}
              {loc.multiLocation && `${loc.groups.length} locations · `}
              {pkgCount(s.packages.length)}
            </span>
          </small>
        </span>
        {at != null && <span>{time(at)}</span>}
        <ChevronRight size={15} />
      </button>
    </div>
  );
});

export const StopList = memo(function StopList({
  stops,
  selected,
  loadingStopId,
  focusLoc,
  onHoverLoc,
  onSelectLoc,
  lockedLoc,
  children,
  tab,
  search,
  filter,
  ...other
}: Props) {
  const query = search.trim().toLowerCase();
  const rows = useMemo(() => visibleStops(stops, tab, query), [stops, tab, query]);
  const next = useMemo(() => nextStop(stops), [stops]);
  const anchor = tab === 'all' && !query ? (next ?? rows.at(-1)) : undefined;
  const listRef = useRef<HTMLDivElement>(null);
  const returnTo = useRef<HTMLButtonElement | null>(null);
  useLayoutEffect(() => {
    if (selected) {
      returnTo.current =
        listRef.current?.querySelector<HTMLButtonElement>('[data-active="true"] button') ?? null;
    } else {
      returnTo.current?.focus({ preventScroll: true });
      returnTo.current = null;
    }
  }, [selected]);
  const anchored = useRef<string>(undefined);
  useLayoutEffect(() => {
    if (tab !== 'all' || query) {
      anchored.current = undefined;
      return;
    }
    const list = listRef.current;
    const key = `${tab}\0${query}`;
    if (!list || !rows.length || anchored.current === key) return;
    // Opening from the map or Issues already positioned the selected row.
    if (selected) {
      anchored.current = key;
      return;
    }
    const target = list.querySelector<HTMLElement>('[data-anchor="true"]');
    if (!target) return;
    anchored.current = key;
    const scroller = getComputedStyle(list).overflowY === 'visible' ? list.parentElement! : list;
    const top = target.offsetTop + (list === scroller ? 0 : list.offsetTop);
    const context = Math.min(target.offsetHeight, 56);
    scroller.scrollTo({ top: Math.max(0, top - context), behavior: 'instant' });
  }, [tab, query, selected, rows.length]);
  const counts = useMemo(() => {
    const totals: Record<StopTab, number> = { all: stops.length, left: 0, completed: 0, issue: 0 };
    for (const s of stops) totals[stopState(s)]++;
    return totals;
  }, [stops]);
  return (
    <>
      <div className="lr-itinerary" inert={!!selected} aria-hidden={!!selected}>
        {children}
        <div className="lr-tabs" role="group" aria-label="Stop status">
          {(Object.keys(stopTabs) as StopTab[]).map((key) => (
            <button
              key={key}
              data-state={key}
              aria-pressed={!query && key === tab}
              onClick={() => filter(key, '')}
            >
              {stopTabs[key]}
              <b data-nonzero={counts[key] > 0}>{counts[key]}</b>
            </button>
          ))}
        </div>
        <div className="lr-search">
          <SearchInput
            type="search"
            label="Search stops"
            placeholder="Stop, address, TBA, DAN or tote"
            value={search}
            onChange={(text) => filter(tab, text)}
          />
        </div>
        <WindowRows
          listRef={listRef}
          key={tab + query}
          rows={rows}
          selected={selected}
          anchor={anchor}
          keyOf={(s) => s.id}
          estimate={() => 56}
          empty={<div className="lr-empty">{query ? 'No matching stops' : 'No stops'}</div>}
        >
          {(s) => (
            <StopRow
              {...other}
              key={s.id}
              row={s}
              next={s === next}
              anchor={s === anchor}
              active={selected === s}
            />
          )}
        </WindowRows>
      </div>
      {selected && (
        <StopDetails
          key={selected.id}
          stop={selected}
          rows={rows}
          time={other.time}
          select={other.select}
          loading={loadingStopId === selected.id}
          focusLoc={focusLoc}
          lockedLoc={lockedLoc}
          onHoverLoc={onHoverLoc}
          onSelectLoc={onSelectLoc}
        />
      )}
    </>
  );
});
