import { WindowRows } from './WindowRows.js';
import {
  memo,
  useCallback,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from 'react';
import { ChevronDown } from 'lucide-react';
import { SearchInput } from '../../../core/shell/frontend/ui/index.js';
import type { LiveParcel, LiveStop } from '../api/index.js';
import type { HoverStore } from './hover.js';
import {
  formatDistance,
  formatOutcome,
  issueCode,
  nextStop,
  parseTote,
  stopIssueTags,
  stopLocations,
  stopState,
  stopTabs,
  visibleStops,
  type Clock,
  type StopTab,
} from './model.js';

const pkgCount = (n: number) => `${n} ${n === 1 ? 'package' : 'packages'}`;

function ParcelRow({ parcel: p, time }: { parcel: LiveParcel; time: Clock }) {
  const tote = parseTote(p.tote);

  const code = p.status === 'issue' && p.reason ? issueCode(p.reason) : null;
  const outcome = formatOutcome(p);
  const when = p.executedAt != null ? time(p.executedAt) : null;
  const icon = p.status === 'issue' ? '!' : p.status === 'delivered' ? '✓' : '•';
  return (
    <div className="lr-pkg">
      <div className="lr-pkg-top">
        <span className="lr-pkg-ico" data-state={p.status} aria-hidden="true">
          {icon}
        </span>
        <span className="lr-pkg-tba">{p.tracking ?? 'Package'}</span>
        {(tote || p.driverAid) && (
          <span className="lr-tote-dan">
            {tote && (
              <span className="lr-tote">
                <i className="lr-tote-dot" style={{ background: tote.color }} />
                {tote.label}
              </span>
            )}
            {tote && p.driverAid && <span className="lr-tote-sep">/</span>}
            {p.driverAid && <span className="lr-dan">{p.driverAid}</span>}
          </span>
        )}
      </div>
      {(p.status !== 'picked_up' || p.task === 'PICK_UP') && (
        <div className="lr-pkg-meta">
          {code && <span className="lr-issue-tag">{code}</span>}
          <b data-state={p.status}>{outcome}</b>
          {when && <span>· {when}</span>}
          {p.status === 'left' && p.startAt != null && p.endAt != null && (
            <span>
              · {time(p.startAt)} – {time(p.endAt)}
            </span>
          )}
        </div>
      )}
    </div>
  );
}

type Props = {
  stops: LiveStop[];
  selected?: LiveStop;
  loadingStopId?: string;
  focusLoc?: string;
  onHoverLoc: (key?: string) => void;
  onToggleLoc: (key: string) => void;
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
  loadingDetails,
  focusLoc,
  onHoverLoc,
  onToggleLoc,
  next,
  anchor,
  time,
  hover,
  select,
}: {
  row: LiveStop;
  active: boolean;
  loadingDetails: boolean;
  focusLoc?: string;
  onHoverLoc: (key?: string) => void;
  onToggleLoc: (key: string) => void;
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
  const at =
    state === 'left'
      ? (s.expectedAt ?? s.plannedAt)
      : s.packages.find(
          (p) => p.executedAt != null && (p.status !== 'picked_up' || p.task === 'PICK_UP'),
        )?.executedAt;
  const heading =
    (s.address || 'Stop ' + s.number) + (loc.multiLocation ? ` (+${loc.groups.length - 1})` : '');
  const ref = useRef<HTMLDivElement>(null);
  const disclosure = useRef<HTMLDivElement>(null);
  const [mounted, setMounted] = useState(active);
  useLayoutEffect(() => {
    if (active) {
      setMounted(true);
      return;
    }
    if (!mounted) return;
    // Retain only the closing content while its grid collapses. Reduced
    // motion and a close before the first paint have no transition.
    const transitions = disclosure.current?.getAnimations();
    if (!transitions?.length) {
      setMounted(false);
      return;
    }
    let closed = true;
    void Promise.allSettled(transitions.map((t) => t.finished)).then(() => {
      if (closed) setMounted(false);
    });
    return () => {
      closed = false;
    };
  }, [active, mounted]);
  useLayoutEffect(() => {
    const node = ref.current;
    const list = node?.parentElement;
    if (!active || !node || !list) return;
    const reduce = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
    const scroller = getComputedStyle(list).overflowY === 'visible' ? list.parentElement! : list;
    let top = node.offsetTop + (list === scroller ? 0 : list.offsetTop);
    for (const panel of list.querySelectorAll<HTMLElement>('.lr-stop > .lr-disclosure[inert]')) {
      if (panel.parentElement === node || panel.offsetTop >= node.offsetTop) break;
      top -= panel.offsetHeight;
    }
    scroller.scrollTo({ top: top - 6, behavior: reduce ? 'instant' : 'smooth' });
  }, [active]);
  const bulk = s.packages.length >= 6;
  return (
    <div
      ref={ref}
      className="lr-stop"
      data-row={s.id}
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
        <ChevronDown size={15} />
      </button>
      <div ref={disclosure} className="lr-disclosure" inert={!active} aria-hidden={!active}>
        <div>
          {(active || mounted) && (
            <div className="lr-stop-panel">
              {(loc.multiLocation || loc.animal) && (
                <div className="lr-flags">
                  {loc.multiLocation && (
                    <span className="lr-flag lr-flag-multi">Multi-location</span>
                  )}
                  {loc.animal && <span className="lr-flag lr-flag-dog">Animal present</span>}
                </div>
              )}
              <div className="lr-times">
                {s.expectedAt != null && (
                  <span>
                    Expected <b>{time(s.expectedAt)}</b>
                  </span>
                )}
                <span>
                  Planned <b>{time(s.plannedAt)}</b>
                </span>
              </div>
              {loadingDetails && <div className="lr-stop-loading">Loading tote &amp; notes…</div>}
              <div className={bulk ? 'lr-loc-list lr-loc-bulk' : 'lr-loc-list'}>
                {loc.groups.map((group) => {
                  const interactive = loc.multiLocation;
                  const hot = interactive && focusLoc === group.key;
                  const dim = interactive && !!focusLoc && focusLoc !== group.key;
                  return (
                    <div
                      key={group.key}
                      className="lr-loc-card"
                      data-interactive={interactive || undefined}
                      data-hot={hot || undefined}
                      data-dim={dim || undefined}
                      onPointerEnter={interactive ? () => onHoverLoc(group.key) : undefined}
                      onPointerLeave={interactive ? () => onHoverLoc(undefined) : undefined}
                      onClick={interactive ? () => onToggleLoc(group.key) : undefined}
                    >
                      {loc.multiLocation && (
                        <div className="lr-loc-head">
                          <span className="lr-loc-num">{group.index}</span>
                          <span className="lr-loc-addr">{group.address}</span>
                          {state === 'completed' && group.maxFeet != null && (
                            <span className="lr-loc-dist" data-far={group.far || undefined}>
                              {formatDistance(group.maxFeet)}
                            </span>
                          )}
                          <small>
                            {group.packages.length} {group.packages.length === 1 ? 'pkg' : 'pkgs'}
                          </small>
                        </div>
                      )}
                      {(group.accessCodes.length > 0 || group.notes.length > 0) && (
                        <div className="lr-note-box">
                          {group.accessCodes.length > 0 && (
                            <div className="lr-access-codes">
                              {group.accessCodes.map((code) => (
                                <span key={code} className="lr-code-chip">
                                  Code {code}
                                </span>
                              ))}
                            </div>
                          )}
                          {group.notes.length > 0 && (
                            <p>
                              <b>Notes:</b> {group.notes.join(' · ')}
                            </p>
                          )}
                        </div>
                      )}
                      {group.packages.map((p) => (
                        <ParcelRow key={p.id} parcel={p} time={time} />
                      ))}
                    </div>
                  );
                })}
              </div>
            </div>
          )}
        </div>
      </div>
    </div>
  );
});

export const StopList = memo(function StopList({
  stops,
  selected,
  loadingStopId,
  focusLoc,
  onHoverLoc,
  onToggleLoc,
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
            loadingDetails={selected === s && loadingStopId === s.id}
            focusLoc={selected === s ? focusLoc : undefined}
            onHoverLoc={onHoverLoc}
            onToggleLoc={onToggleLoc}
          />
        )}
      </WindowRows>
    </>
  );
});
