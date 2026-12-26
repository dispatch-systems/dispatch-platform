import {
  memo,
  useCallback,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from 'react';
import { ChevronDown, ChevronLeft, ChevronRight } from 'lucide-react';
import { SearchInput } from '../../../core/shell/frontend/ui/index.js';
import type { LiveParcel, LiveStop } from '../api/index.js';
import type { HoverStore } from './hover.js';
import {
  formatReason,
  nextStop,
  stopIssueTags,
  stopState,
  stopTabs,
  visibleStops,
  type Clock,
  type StopTab,
} from './model.js';

const packageLabels: Record<string, string> = {
  picked_up: 'Picked up',
  delivered: 'Delivered',
  issue: 'Issue',
  left: 'On van',
};

const count = (s: LiveStop) =>
  s.packages.length + (s.packages.length === 1 ? ' package' : ' packages');

function Parcel({ parcel: p, time }: { parcel: LiveParcel; time: Clock }) {
  const [open, setOpen] = useState(false);
  return (
    <div className="lr-parcel">
      <button aria-expanded={open} onClick={() => setOpen(!open)}>
        <span className="lr-grow">
          <b>{p.tracking ?? p.task ?? 'Package'}</b>
          {(p.startAt != null || p.endAt != null) && (
            <small>
              {time(p.startAt)} – {time(p.endAt)}
            </small>
          )}
        </span>
        <span className="lr-parcel-status" data-state={p.status}>
          {packageLabels[p.status] ?? p.status}
        </span>
        <ChevronDown size={13} />
      </button>
      <div className="lr-disclosure" inert={!open} aria-hidden={!open}>
        <div>
          <dl>
            {p.order && (
              <>
                <dt>Order</dt>
                <dd>{p.order}</dd>
              </>
            )}
            {p.task && (
              <>
                <dt>Task</dt>
                <dd>{p.task}</dd>
              </>
            )}
            {p.executedAt != null && (
              <>
                <dt>Scanned</dt>
                <dd>{time(p.executedAt)}</dd>
              </>
            )}
            {p.reason && (
              <>
                <dt>Reason</dt>
                <dd>{formatReason(p.reason)}</dd>
              </>
            )}
          </dl>
        </div>
      </div>
    </div>
  );
}

type Props = {
  stops: LiveStop[];
  selected?: LiveStop;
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
  previous,
  following,
}: {
  row: LiveStop;
  active: boolean;
  next: boolean;
  anchor: boolean;
  previous?: LiveStop;
  following?: LiveStop;
} & Pick<Props, 'time' | 'hover' | 'select'>) {
  const hot = useSyncExternalStore(
    useCallback((cb) => hover.subscribeKey(s.id, cb), [hover, s.id]),
    () => hover.get() === s.id,
  );
  const state = stopState(s);
  const issueTags = useMemo(() => (state === 'issue' ? stopIssueTags(s) : []), [s, state]);
  const at =
    state === 'left'
      ? (s.expectedAt ?? s.plannedAt)
      : s.packages.find((p) => p.executedAt != null)?.executedAt;
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const node = ref.current;
    const list = node?.parentElement;
    if (!active || !node || !list) return;
    const reduce = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
    // A previous row can still be collapsing above the new one. Scroll to where
    // this row will settle, independent of the previous parcel count.
    const scroller = getComputedStyle(list).overflowY === 'visible' ? list.parentElement! : list;
    let top = node.offsetTop + (list === scroller ? 0 : list.offsetTop);
    for (const panel of list.querySelectorAll<HTMLElement>('.lr-stop > .lr-disclosure[inert]')) {
      if (panel.parentElement === node || panel.offsetTop >= node.offsetTop) break;
      top -= panel.offsetHeight;
    }
    scroller.scrollTo({ top: top - 6, behavior: reduce ? 'instant' : 'smooth' });
  }, [active]);
  return (
    <div
      ref={ref}
      className="lr-stop"
      data-active={active}
      data-highlight={hot}
      data-anchor={anchor || undefined}
    >
      <button
        className="lr-stop-row"
        aria-expanded={active}
        onClick={() => select(active ? undefined : s)}
        onPointerEnter={() => hover.set(s.id)}
        onPointerLeave={() => hover.clear(s.id)}
      >
        <span className="lr-face" data-state={state} data-next={next || undefined}>
          {s.number}
        </span>
        <span className="lr-grow">
          <b>{s.address || 'Stop ' + s.number}</b>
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
              {count(s)}
            </span>
          </small>
        </span>
        {at != null && <span>{time(at)}</span>}
        <ChevronDown size={15} />
      </button>
      <div className="lr-disclosure" inert={!active} aria-hidden={!active}>
        <div>
          <div className="lr-stop-panel">
            <div className="lr-times">
              <span>
                Expected <b>{time(s.expectedAt)}</b>
              </span>
              <span>
                Planned <b>{time(s.plannedAt)}</b>
              </span>
              <span className="lr-stop-nav">
                <button
                  disabled={!previous}
                  aria-label="Previous stop"
                  onClick={() => select(previous)}
                >
                  <ChevronLeft size={14} />
                </button>
                <button
                  disabled={!following}
                  aria-label="Next stop"
                  onClick={() => select(following)}
                >
                  <ChevronRight size={14} />
                </button>
              </span>
            </div>
            <div className="lr-parcels">
              {s.packages.map((p) => (
                <Parcel key={p.id} parcel={p} time={time} />
              ))}
            </div>
          </div>
        </div>
      </div>
    </div>
  );
});

export const StopList = memo(function StopList({
  stops,
  selected,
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
  const anchored = useRef<string>(undefined);
  useLayoutEffect(() => {
    if (tab !== 'all' || query) {
      anchored.current = undefined;
      return;
    }
    const list = listRef.current;
    const key = `${tab}\0${query}`;
    if (!list || !rows.length || selected || anchored.current === key) return;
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
          placeholder="Stop, address or tracking ID"
          value={search}
          onChange={(text) => filter(tab, text)}
        />
      </div>
      <div ref={listRef} className="lr-scroll lr-stops" key={tab + query}>
        {rows.map((s, i) => (
          <StopRow
            {...other}
            key={s.id}
            row={s}
            next={s === next}
            anchor={s === anchor}
            active={selected === s}
            previous={rows[i - 1]}
            following={rows[i + 1]}
          />
        ))}
        {!rows.length && <div className="lr-empty">{query ? 'No matching stops' : 'No stops'}</div>}
      </div>
    </>
  );
});
