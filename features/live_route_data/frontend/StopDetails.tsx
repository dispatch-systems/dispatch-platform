import { useLayoutEffect, useMemo, useRef, useState, type Ref } from 'react';
import {
  ArrowLeft,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  Check,
  Clock3,
  X,
  MapPin,
  StickyNote,
} from 'lucide-react';
import { SearchInput } from '../../../core/shell/frontend/ui/index.js';
import type { LiveParcel, LiveStop } from '../api/index.js';
import {
  formatDistance,
  formatOutcome,
  matchesPackage,
  parcelState,
  parseTote,
  stopLocations,
  stopState,
  type Clock,
  type StopLocationGroup,
  type StopTab,
} from './model.js';
import './stop-details.css';

export const pkgCount = (n: number) => `${n} ${n === 1 ? 'package' : 'packages'}`;

export function stopTime(s: LiveStop) {
  return stopState(s) === 'left'
    ? (s.expectedAt ?? s.plannedAt)
    : s.packages.find(
        (p) => p.executedAt != null && (p.status !== 'picked_up' || p.task === 'PICK_UP'),
      )?.executedAt;
}

export function Notes({ notes, accessCodes }: Pick<StopLocationGroup, 'notes' | 'accessCodes'>) {
  if (!notes.length && !accessCodes.length) return null;
  return (
    <div className="lr-stop-notes">
      <StickyNote size={16} aria-hidden />
      <div>
        {accessCodes.map((code) => (
          <b key={code}>Code {code}</b>
        ))}
        {notes.map((note) => (
          <p key={note}>{note}</p>
        ))}
      </div>
    </div>
  );
}

type Props = {
  stop: LiveStop;
  rows: LiveStop[];
  select: (stop?: LiveStop) => void;
  time: Clock;
  loading: boolean;
  focusLoc?: string;
  lockedLoc?: string;
  onHoverLoc: (key?: string) => void;
  onSelectLoc: (key?: string) => void;
};

export function StopDetails({
  stop,
  rows,
  select,
  time,
  loading,
  focusLoc,
  lockedLoc,
  onHoverLoc,
  onSelectLoc,
}: Props) {
  const { groups, multiLocation, animal } = useMemo(() => stopLocations(stop), [stop]);
  const index = rows.indexOf(stop);
  const completed = stopState(stop) === 'completed';
  const address = stop.address || groups[0]?.address || 'Stop ' + stop.number;
  const label = (g: StopLocationGroup) => {
    if (g.address === address) return multiLocation ? 'Location ' + g.index : 'Delivery location';
    return g.address.startsWith(address + ', ') ? g.address.slice(address.length + 2) : g.address;
  };
  const notes =
    groups[0]?.notes.filter((note) => groups.every((g) => g.notes.includes(note))) ?? [];
  const codes =
    groups[0]?.accessCodes.filter((code) => groups.every((g) => g.accessCodes.includes(code))) ??
    [];
  const [search, setSearch] = useState('');
  const [tab, setTab] = useState<StopTab>('all');
  // A new search starts on its first hit. Selecting a location clears that hit until
  // another package is chosen or the search changes.
  const [selected, setSelected] = useState<string | null>();
  const query = search.trim().toLowerCase();
  const { counts, visible, matches } = useMemo(
    () => packagesFor(groups, tab, query),
    [groups, tab, query],
  );
  const current =
    selected === null
      ? undefined
      : (matches.find((m) => m.id === selected) ?? (query ? matches[0] : undefined));
  const activeRow = useRef<HTMLButtonElement>(null);
  const back = useRef<HTMLButtonElement>(null);
  const body = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    back.current?.focus({ preventScroll: true });
  }, []);
  const filter = (value: StopTab, text: string) => {
    setSearch(text);
    if (value === tab && text.trim().toLowerCase() === query) return;
    setTab(value);
    setSelected(undefined);
    onHoverLoc();
    onSelectLoc();
    if (body.current) body.current.scrollTop = 0;
  };
  const move = (step: number) => {
    if (!matches.length) return;
    const pos = current ? matches.indexOf(current) : step === 1 ? -1 : 0;
    setSelected(matches[(pos + step + matches.length) % matches.length]!.id);
  };
  useLayoutEffect(() => {
    if (!current) return;
    onSelectLoc(current.key);
    if (query) activeRow.current?.scrollIntoView({ block: 'center', behavior: 'instant' });
  }, [tab, query, current?.id, current?.key, onSelectLoc]);

  // A map pin can point to a location excluded by the package filters.
  const jump = (key: string) => {
    const group = groups.find((g) => g.key === key);
    if (!group) return;
    // A pin takes over from the package, even when both locations are visible.
    setSelected(null);
    const section = body.current?.querySelector('[data-location="' + group.index + '"]');
    if (section) section.scrollIntoView({ block: 'start', behavior: 'instant' });
    else {
      setTab('all');
      setSearch('');
    }
  };
  useLayoutEffect(() => {
    if (lockedLoc && lockedLoc !== current?.key) jump(lockedLoc);
  }, [lockedLoc, tab, query]);
  const navigate = (step: number) => {
    const next = index >= 0 && rows[index + step];
    if (next) select(next);
  };
  const pickup = stop.packages.some((p) => p.task === 'PICK_UP');
  const tabs = {
    all: 'All',
    issue: 'Issues',
    completed: pickup ? 'Done' : 'Delivered',
    left: pickup ? 'Left' : 'On van',
  };
  const planned = time(stop.plannedAt);
  const expected = stop.expectedAt == null ? null : time(stop.expectedAt);
  return (
    <div
      className="lr-stop-view"
      onKeyDown={(e) => {
        if (
          e.altKey ||
          e.ctrlKey ||
          e.metaKey ||
          e.shiftKey ||
          !(e.target instanceof HTMLButtonElement)
        )
          return;
        if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') {
          e.preventDefault();
          navigate(e.key === 'ArrowLeft' ? -1 : 1);
        }
      }}
    >
      <div className="lr-stop-nav">
        <button ref={back} onClick={() => select()}>
          <ArrowLeft size={17} />
          All stops
        </button>
        <button aria-label="Previous stop" disabled={index <= 0} onClick={() => navigate(-1)}>
          <ChevronLeft size={17} />
        </button>
        <h3>Stop {stop.number}</h3>
        <button
          aria-label="Next stop"
          disabled={index < 0 || index >= rows.length - 1}
          onClick={() => navigate(1)}
        >
          <ChevronRight size={17} />
        </button>
      </div>
      <div className="lr-stop-panel">
        <header>
          <div className="lr-stop-title">
            <h2>{address}</h2>
            <span>{pkgCount(stop.packages.length)}</span>
          </div>
          <div className="lr-times">
            <span>
              {expected === planned ? 'Planned & expected' : 'Planned'} <b>{planned}</b>
            </span>
            {expected && expected !== planned && (
              <span>
                Expected <b>{expected}</b>
              </span>
            )}
            {animal && <b className="lr-animal">Animal present</b>}
          </div>
        </header>
        <div className="lr-package-tabs" role="group" aria-label="Package status">
          {(Object.keys(tabs) as StopTab[]).map((key) => (
            <button
              key={key}
              data-state={key}
              disabled={!counts[key]}
              aria-pressed={tab === key}
              onClick={() => filter(key, search)}
            >
              {tabs[key]} <b>{counts[key]}</b>
            </button>
          ))}
        </div>
        <div
          className="lr-search lr-finder"
          onKeyDown={(e) => {
            if (e.key === 'Enter' && e.target instanceof HTMLInputElement && query) {
              e.preventDefault();
              move(e.shiftKey ? -1 : 1);
            }
          }}
        >
          <SearchInput
            type="search"
            label="Find package"
            placeholder="Find TBA, DAN or tote"
            value={search}
            onChange={(text) => filter('all', text)}
          />
          <label className="lr-jump">
            <MapPin size={14} />
            {groups.length} {groups.length === 1 ? 'location' : 'locations'}
            {multiLocation && <ChevronDown size={14} />}
            <select
              aria-label="Jump to location"
              value=""
              disabled={!multiLocation}
              onChange={(e) => {
                const key = e.target.value;
                onHoverLoc();
                setSelected(null);
                onSelectLoc(key);
                if (key === lockedLoc) jump(key);
              }}
            >
              <option value="" disabled>
                Jump to…
              </option>
              {groups.map((g) => (
                <option key={g.key} value={g.key}>
                  {g.index} · {label(g)} · {pkgCount(g.packages.length)}
                </option>
              ))}
            </select>
          </label>
        </div>
        <div className="lr-package-cols">
          <span>Tracking ID</span>
          <span>Tote</span>
          <span>DAN</span>
        </div>
        <div className="lr-stop-body" ref={body}>
          {multiLocation && <Notes notes={notes} accessCodes={codes} />}
          {!visible.length && (
            <div className="lr-empty" role="status">
              No matches
            </div>
          )}
          {visible.map(({ group: g, items }) => {
            const filtered = items.length !== g.packages.length;
            return (
              <section key={g.key} data-location={g.index} aria-label={'Location ' + g.index}>
                <button
                  className="lr-location"
                  data-hot={focusLoc === g.key || undefined}
                  aria-pressed={lockedLoc === g.key}
                  disabled={!g.planned}
                  onPointerEnter={() => onHoverLoc(g.key)}
                  onPointerLeave={() => onHoverLoc()}
                  onClick={() => {
                    setSelected(null);
                    onSelectLoc(lockedLoc === g.key && !current ? undefined : g.key);
                  }}
                >
                  <span>{g.index}</span>
                  <b>{label(g)}</b>
                  {filtered ? (
                    <small>
                      {items.length} of {g.packages.length}
                    </small>
                  ) : (
                    multiLocation && <small>{pkgCount(items.length)}</small>
                  )}
                  {g.maxFeet != null && completed && (
                    <small data-far={g.far || undefined}>Scan · {formatDistance(g.maxFeet)}</small>
                  )}
                  {g.planned && <MapPin size={14} />}
                </button>
                {items.map((p) => (
                  <PackageRow
                    key={p.id}
                    parcel={p}
                    time={time}
                    active={p.id === current?.id && lockedLoc === g.key}
                    ref={p.id === current?.id ? activeRow : undefined}
                    onSelect={() => {
                      const clear = p.id === current?.id && lockedLoc === g.key;
                      setSelected(clear ? null : p.id);
                      onSelectLoc(clear ? undefined : g.key);
                    }}
                  />
                ))}
                <Notes
                  notes={g.notes.filter((n) => !multiLocation || !notes.includes(n))}
                  accessCodes={g.accessCodes.filter((c) => !multiLocation || !codes.includes(c))}
                />
              </section>
            );
          })}
        </div>
        {loading && <div role="status">Loading tote &amp; notes…</div>}
      </div>
    </div>
  );
}

function packagesFor(groups: StopLocationGroup[], tab: StopTab, query: string) {
  const counts: Record<StopTab, number> = { all: 0, issue: 0, completed: 0, left: 0 };
  const visible = [];
  const matches = [];
  for (const group of groups) {
    const items = [];
    for (const p of group.packages) {
      const state = parcelState(p);
      counts.all++;
      counts[state]++;
      if (tab !== 'all' && state !== tab) continue;
      if (query && !matchesPackage(p, query)) continue;
      items.push(p);
      matches.push({ key: group.key, id: p.id, exact: p.driverAid?.toLowerCase() === query });
    }
    if (items.length) visible.push({ group, items });
  }
  // Exact driver aid numbers win over partial matches, without reordering the list.
  if (query) matches.sort((a, b) => Number(b.exact) - Number(a.exact));
  return { counts, visible, matches };
}

function PackageRow({
  parcel: p,
  time,
  active,
  ref,
  onSelect,
}: {
  parcel: LiveParcel;
  time: Clock;
  active: boolean;
  ref?: Ref<HTMLButtonElement>;
  onSelect: () => void;
}) {
  const state = parcelState(p);
  const tote = parseTote(p.tote);
  const Icon = state === 'completed' ? Check : state === 'issue' ? X : Clock3;
  const result =
    state === 'left' ? (p.task === 'PICK_UP' ? 'Awaiting pickup' : 'On van') : formatOutcome(p);
  const outcome =
    p.status === 'delivered' && result !== 'Delivered'
      ? 'Delivered to ' + result.toLowerCase()
      : result;
  return (
    <button ref={ref} className="lr-package" aria-current={active || undefined} onClick={onSelect}>
      <span>{p.tracking || 'Package'}</span>
      <span className="lr-tote" title={p.tote ?? undefined}>
        {tote && <i style={{ background: tote.color }} />}
        {tote?.name ?? '—'}
      </span>
      <b>{p.driverAid || '—'}</b>
      <span className="lr-result" data-state={state}>
        <Icon aria-hidden size={15} strokeWidth={3} />
        <span>{outcome}</span>
        {state !== 'left' && p.executedAt != null && <time>{time(p.executedAt)}</time>}
        {state === 'left' && p.startAt != null && p.endAt != null && (
          <time>
            {time(p.startAt)} – {time(p.endAt)}
          </time>
        )}
      </span>
    </button>
  );
}
