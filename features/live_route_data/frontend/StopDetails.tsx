import { Fragment, useLayoutEffect, useMemo, useRef, useState } from 'react';
import {
  ArrowLeft,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  ChevronUp,
  MapPin,
  StickyNote,
} from 'lucide-react';
import { SearchInput } from '../../../core/shell/frontend/ui/index.js';
import type { LiveParcel, LiveStop } from '../api/index.js';
import {
  formatDistance,
  formatOutcome,
  issueCode,
  parseTote,
  stopLocations,
  stopState,
  type Clock,
  type StopLocationGroup,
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

function commonOutcome(packages: LiveParcel[]) {
  const first = packages[0];
  return first &&
    packages.every(
      (p) =>
        p.status === first.status &&
        p.reason === first.reason &&
        p.task === first.task &&
        p.executedAt === first.executedAt &&
        p.startAt === first.startAt &&
        p.endAt === first.endAt,
    )
    ? first
    : undefined;
}

function Outcome({
  parcel: p,
  time,
  summary,
}: {
  parcel: LiveParcel;
  time: Clock;
  summary?: boolean;
}) {
  if (p.status === 'picked_up' && p.task !== 'PICK_UP') return null;
  return (
    <div className="lr-outcome" data-state={p.status}>
      {p.status === 'issue' && p.reason && (
        <span className="lr-issue-tag">{issueCode(p.reason)}</span>
      )}
      <b>{formatOutcome(p)}</b>
      {p.executedAt != null && (!summary || p.status === 'left') && (
        <span>· {time(p.executedAt)}</span>
      )}
      {p.status === 'left' && p.startAt != null && p.endAt != null && (
        <span>
          · {time(p.startAt)} – {time(p.endAt)}
        </span>
      )}
    </div>
  );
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

function PackageRows({
  packages,
  time,
  shared,
  match,
}: {
  packages: LiveParcel[];
  time: Clock;
  shared: boolean;
  match?: string;
}) {
  const hasDan = packages.some((p) => p.driverAid);
  return packages.map((p, i) => {
    const tote = parseTote(p.tote);
    return (
      <Fragment key={p.id}>
        {(i === 0 || p.tote !== packages[i - 1]?.tote) && (tote || hasDan) && (
          <div className="lr-bag">
            {tote && (
              <>
                Tote <i style={{ background: tote.color }} />
                <b>{tote.label}</b>
              </>
            )}
            {hasDan && <span>DAN</span>}
          </div>
        )}
        <div className="lr-package" aria-current={p.id === match || undefined}>
          <div>
            <span>{p.tracking ?? 'Package'}</span>
            {p.driverAid && <b>{p.driverAid}</b>}
          </div>
          {!shared && <Outcome parcel={p} time={time} />}
        </div>
      </Fragment>
    );
  });
}

function findPackages(groups: StopLocationGroup[], query: string) {
  if (!query) return [];
  const matches = [];
  for (const group of groups) {
    for (const p of group.packages) {
      const dan = p.driverAid?.toLowerCase();
      if (
        [dan, p.tracking, p.tote, parseTote(p.tote)?.label].some((s) =>
          s?.toLowerCase().includes(query),
        )
      ) {
        matches.push({ id: p.id, key: group.key, exact: dan === query });
      }
    }
  }
  return matches.sort((a, b) => Number(b.exact) - Number(a.exact));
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
  const state = stopState(stop);
  const at = stopTime(stop);
  const shared = commonOutcome(stop.packages);
  const planned = time(stop.plannedAt);
  const expected = stop.expectedAt == null ? null : time(stop.expectedAt);
  const address = stop.address || groups[0]?.address || 'Stop ' + stop.number;
  const label = (g: StopLocationGroup) =>
    g.address === address ? 'Location ' + g.index : g.address;
  const notes =
    groups[0]?.notes.filter((note) => groups.every((g) => g.notes.includes(note))) ?? [];
  const accessCodes =
    groups[0]?.accessCodes.filter((code) => groups.every((g) => g.accessCodes.includes(code))) ??
    [];
  const index = rows.indexOf(stop);
  const [search, setSearch] = useState('');
  const query = search.trim().toLowerCase();
  const matches = useMemo(() => findPackages(groups, query), [groups, query]);
  const [cursor, setCursor] = useState(0);
  const current = matches.length ? cursor % matches.length : 0;
  const match = matches[current];
  const move = (step: number) => {
    if (matches.length) setCursor((current + step + matches.length) % matches.length);
  };
  const back = useRef<HTMLButtonElement>(null);
  const body = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    back.current?.focus({ preventScroll: true });
  }, []);
  useLayoutEffect(() => {
    if (!match) return;
    onSelectLoc(match.key);
    body.current
      ?.querySelector('.lr-package[aria-current]')
      ?.scrollIntoView({ block: 'center', behavior: 'instant' });
  }, [query, match?.id, match?.key, onSelectLoc]);
  const jump = (key: string) => {
    const location = groups.find((g) => g.key === key);
    if (location)
      body.current
        ?.querySelector('[data-location="' + location.index + '"]')
        ?.scrollIntoView({ block: 'start', behavior: 'instant' });
  };
  useLayoutEffect(() => {
    if (lockedLoc && lockedLoc !== match?.key) jump(lockedLoc);
  }, [lockedLoc]);
  return (
    <div className="lr-stop-view">
      <div className="lr-stop-nav">
        <button ref={back} onClick={() => select()}>
          <ArrowLeft size={17} />
          All stops
        </button>
        <button
          aria-label="Previous stop"
          disabled={index <= 0}
          onClick={() => select(rows[index - 1])}
        >
          <ChevronLeft size={17} />
        </button>
        <h3>Stop {stop.number}</h3>
        <button
          aria-label="Next stop"
          disabled={index < 0 || index >= rows.length - 1}
          onClick={() => select(rows[index + 1])}
        >
          <ChevronRight size={17} />
        </button>
      </div>
      <div className="lr-stop-body" ref={body}>
        <header>
          <div className="lr-line">
            <span className="lr-face" data-state={state}>
              {stop.number}
            </span>
            <div>
              <h2>{address}</h2>
              {multiLocation && groups.length + ' locations · '}
              {pkgCount(stop.packages.length)}
            </div>
            {at != null && <strong>{time(at)}</strong>}
          </div>
          <div className="lr-stop-summary">
            {shared && <Outcome parcel={shared} time={time} summary />}
            {animal && <b className="lr-animal">Animal present</b>}
            <div className="lr-times">
              {expected === planned ? (
                <span>
                  Planned &amp; expected <b>{planned}</b>
                </span>
              ) : (
                <>
                  {expected && (
                    <span>
                      Expected <b>{expected}</b>
                    </span>
                  )}
                  <span>
                    Planned <b>{planned}</b>
                  </span>
                </>
              )}
            </div>
          </div>
          {loading && <div role="status">Loading tote &amp; notes…</div>}
          <Notes notes={notes} accessCodes={accessCodes} />
        </header>
        {stop.packages.length > 1 && (
          <div
            className="lr-search lr-finder"
            onKeyDown={(event) => {
              if (event.key === 'Enter' && event.target instanceof HTMLInputElement) {
                event.preventDefault();
                move(event.shiftKey ? -1 : 1);
              }
            }}
          >
            <SearchInput
              type="search"
              label="Find package"
              placeholder="Find TBA, DAN or tote"
              value={search}
              onChange={(value) => {
                setSearch(value);
                setCursor(0);
                onHoverLoc();
                onSelectLoc();
              }}
            />
            {query ? (
              <div className="lr-results">
                <span role="status">
                  {match ? current + 1 + ' / ' + matches.length : 'No matches'}
                </span>
                {matches.length > 1 && (
                  <>
                    <button aria-label="Previous match" onClick={() => move(-1)}>
                      <ChevronUp size={16} />
                    </button>
                    <button aria-label="Next match" onClick={() => move(1)}>
                      <ChevronDown size={16} />
                    </button>
                  </>
                )}
              </div>
            ) : (
              multiLocation && (
                <label className="lr-jump">
                  <select
                    aria-label="Jump to location"
                    value=""
                    onChange={(e) => {
                      const key = e.target.value;
                      onHoverLoc();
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
                  <ChevronDown size={15} />
                </label>
              )
            )}
          </div>
        )}
        {groups.map((group) => {
          const heading = label(group);
          return (
            <section
              key={group.key}
              data-location={group.index}
              aria-label={'Location ' + group.index}
            >
              {multiLocation && (
                <button
                  className="lr-location"
                  data-hot={focusLoc === group.key || undefined}
                  disabled={!group.planned}
                  onPointerEnter={() => onHoverLoc(group.key)}
                  onPointerLeave={() => onHoverLoc()}
                  onClick={() => onSelectLoc(group.key)}
                >
                  <span>{group.index}</span>
                  <b>{heading}</b>
                  {state === 'completed' && group.maxFeet != null && (
                    <small data-far={group.far || undefined}>{formatDistance(group.maxFeet)}</small>
                  )}
                  <small>{pkgCount(group.packages.length)}</small>
                  {group.planned && <MapPin size={14} />}
                </button>
              )}
              <Notes
                notes={group.notes.filter((n) => !notes.includes(n))}
                accessCodes={group.accessCodes.filter((c) => !accessCodes.includes(c))}
              />
              <PackageRows
                packages={group.packages}
                time={time}
                shared={!!shared}
                match={match?.id}
              />
            </section>
          );
        })}
      </div>
    </div>
  );
}
