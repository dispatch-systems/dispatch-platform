import {
  type CSSProperties,
  memo,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from 'react';
import {
  ArrowDown,
  ArrowUp,
  ArrowUpDown,
  Clock3,
  MapPinOff,
  Package,
  Smartphone,
  Truck,
} from 'lucide-react';
import { SearchInput } from '../../../core/shell/frontend/ui/index.js';
import type { LiveDriver } from '../api/index.js';
import type { HoverStore } from './hover.js';
import {
  defaultSortDir,
  driverSorts,
  initials,
  pace,
  paceLabel,
  paces,
  sortDrivers,
  valid,
  type Clock,
  type DriverSort,
  type Pace,
  type SortDir,
} from './model.js';

function PositionTime({ driver, time }: { driver: LiveDriver; time: Clock }) {
  if (driver.positionAt == null) return null;
  return driver.lastKnown ? (
    <span className="lr-last-seen">
      <Clock3 size={12} />
      Last seen {time(driver.positionAt)}
    </span>
  ) : (
    <span>GPS {time(driver.positionAt)}</span>
  );
}

function Progress({ driver: d }: { driver: LiveDriver }) {
  const percent = (n: number) => Math.max(0, Math.min(100, (n * 100) / Math.max(1, d.total))) + '%';
  return (
    <span className="lr-progress">
      <span style={{ width: percent(d.completed) }} />
      {d.planned != null && <i style={{ left: percent(d.planned) }} />}
    </span>
  );
}

function Face({ driver: d }: { driver: LiveDriver }) {
  return (
    <span className="lr-face" aria-hidden="true">
      {initials(d.name)}
    </span>
  );
}

export function Summary({ driver: d, time }: { driver: LiveDriver; time: Clock }) {
  return (
    <div className="lr-summary" data-pace={pace(d)}>
      <div className="lr-line">
        <Face driver={d} />
        <div className="lr-grow">
          <div className="lr-line lr-summary-title">
            <h2>{d.name}</h2>
            <span className="lr-badge">{paceLabel(d)}</span>
          </div>
          <div className="lr-meta">
            {d.route && <strong>{d.route}</strong>}
            <PositionTime driver={d} time={time} />
            {d.van && (
              <span>
                <Truck />
                Van {d.van}
              </span>
            )}
            {d.phone && (
              <span>
                <Smartphone />
                {d.phone}
              </span>
            )}
          </div>
        </div>
      </div>
      <div className="lr-totals">
        <span>
          <b>{d.completed}</b> / {d.total} stops
        </span>
        {d.finishAt != null && (
          <span>
            Finish <strong>{time(d.finishAt)}</strong>
          </span>
        )}
      </div>
      <Progress driver={d} />
      <div className="lr-meta lr-packages">
        <span>
          <Package />
          <b>{d.packages}</b> pkgs
        </span>
        <span>
          <b>{d.remaining}</b> left
        </span>
        {!!d.issues && <span className="lr-issue">{d.issues} issues</span>}
      </div>
    </div>
  );
}

type FleetProps = {
  drivers: LiveDriver[];
  empty: boolean;
  time: Clock;
  search: string;
  onSearch: (value: string) => void;
  hover: HoverStore;
  prepare: (id: string) => void;
  choose: (id: string) => void;
};

const DriverRow = memo(function DriverRow({
  driver: d,
  hover,
  time,
  prepare,
  choose,
}: {
  driver: LiveDriver;
  hover: HoverStore;
  time: Clock;
  prepare: (id: string) => void;
  choose: (id: string) => void;
}) {
  const hot = useSyncExternalStore(
    useCallback((cb) => hover.subscribeKey(d.id, cb), [hover, d.id]),
    () => hover.get() === d.id,
  );
  const actual = Math.max(0, Math.min(100, (d.completed * 100) / Math.max(1, d.total)));
  const planned =
    d.planned != null ? Math.max(0, Math.min(100, (d.planned * 100) / Math.max(1, d.total))) : null;
  const behind = planned != null && planned > actual;
  const pctLabel = d.total > 0 ? `${Math.round(actual)}% · ${paceLabel(d)}` : paceLabel(d);

  return (
    <button
      className="lr-driver"
      data-pace={pace(d)}
      data-highlight={hot}
      onPointerEnter={() => hover.set(d.id)}
      onPointerLeave={() => hover.clear(d.id)}
      onPointerDown={(e) => {
        if (e.isPrimary && e.pointerType === 'touch') prepare(d.id);
      }}
      onClick={() => choose(d.id)}
    >
      <span className="lr-driver-top">
        {d.route && <strong className="lr-route-chip">{d.route}</strong>}
        <b>{d.name}</b>
        {!valid(d.position ?? d.lastKnown ?? null) && (
          <MapPinOff size={14} aria-label="Position unavailable" />
        )}
        <span className="lr-finish">{d.finishAt != null && time(d.finishAt)}</span>
      </span>
      <span
        className="lr-bar"
        aria-hidden="true"
        style={{ '--lr-actual': `${actual}%` } as CSSProperties}
      >
        {behind && (
          <span
            className="lr-bar-gap"
            style={{ left: `${actual}%`, width: `${planned - actual}%` }}
          />
        )}
        <span className="lr-bar-fill" />
        {planned != null && <i className="lr-bar-tick" style={{ left: `${planned}%` }} />}
        <span className="lr-bar-lbl">
          <span>{pctLabel}</span>
          <span>
            {d.completed}/{d.total}
          </span>
        </span>
      </span>
      <span className="lr-driver-sub">
        <span>
          <strong>
            {d.delivered}/{d.packages}
          </strong>{' '}
          deliveries
          {!!d.issues && (
            <>
              {' · '}
              <span className="lr-issue">
                {d.issues} {d.issues === 1 ? 'issue' : 'issues'}
              </span>
            </>
          )}
        </span>
        <PositionTime driver={d} time={time} />
        {d.van && (
          <span className="lr-van">
            <Truck size={11} />
            Van {d.van}
          </span>
        )}
      </span>
    </button>
  );
});

export const Fleet = memo(function Fleet({
  drivers,
  empty,
  time,
  search,
  onSearch,
  hover,
  prepare,
  choose,
}: FleetProps) {
  const [sortBy, setSortBy] = useState<DriverSort>('pace');
  const [sortDir, setSortDir] = useState<SortDir>(defaultSortDir.pace);
  const [menuOpen, setMenuOpen] = useState(false);
  const sortRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!menuOpen) return;
    const onPointerDown = (event: PointerEvent) => {
      if (!sortRef.current?.contains(event.target as Node)) setMenuOpen(false);
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') setMenuOpen(false);
    };
    document.addEventListener('pointerdown', onPointerDown);
    document.addEventListener('keydown', onKeyDown);
    return () => {
      document.removeEventListener('pointerdown', onPointerDown);
      document.removeEventListener('keydown', onKeyDown);
    };
  }, [menuOpen]);

  const sorted = useMemo(() => sortDrivers(drivers, sortBy, sortDir), [drivers, sortBy, sortDir]);

  function selectSort(key: DriverSort) {
    if (key === sortBy) {
      setSortDir((current) => (current === 'asc' ? 'desc' : 'asc'));
    } else {
      setSortBy(key);
      setSortDir(defaultSortDir[key]);
    }
    setMenuOpen(false);
  }

  const Direction = sortDir === 'asc' ? ArrowUp : ArrowDown;

  return (
    <>
      <div className="lr-search lr-fleet-tools">
        <SearchInput
          type="search"
          label="Search drivers"
          placeholder="Search drivers"
          value={search}
          onChange={onSearch}
        />
        <div className="lr-sort" ref={sortRef}>
          <button
            type="button"
            className="lr-sort-trigger"
            aria-label="Sort drivers"
            aria-haspopup="menu"
            aria-expanded={menuOpen}
            onClick={() => setMenuOpen((open) => !open)}
          >
            <ArrowUpDown size={13} />
            <span>{driverSorts[sortBy]}</span>
            <Direction size={12} />
          </button>
          {menuOpen && (
            <div className="lr-sort-menu" role="menu" aria-label="Sort drivers by">
              {(Object.keys(driverSorts) as DriverSort[]).map((key) => {
                const active = key === sortBy;
                return (
                  <button
                    key={key}
                    type="button"
                    role="menuitemradio"
                    aria-checked={active}
                    className="lr-sort-item"
                    onClick={() => selectSort(key)}
                  >
                    <span>{driverSorts[key]}</span>
                    {active && <Direction size={13} />}
                  </button>
                );
              })}
            </div>
          )}
        </div>
      </div>
      <div className="lr-scroll" key={search + sortBy + sortDir}>
        {sorted.map((d) => (
          <DriverRow
            key={d.id}
            driver={d}
            hover={hover}
            time={time}
            prepare={prepare}
            choose={choose}
          />
        ))}
        {!sorted.length && (
          <div className="lr-empty">{empty ? 'No live routes' : 'No matching drivers'}</div>
        )}
      </div>
    </>
  );
});

const filters: Pace[] = ['ahead', 'onTime', 'risk', 'behind', 'done', 'unknown'];

export function Legend({
  counts,
  selected,
  toggle,
}: {
  counts: Map<Pace, number>;
  selected?: Pace;
  toggle: (group?: Pace) => void;
}) {
  return (
    <div className="lr-legend" role="group" aria-label="Route pace">
      {filters.map((group) => {
        const count = counts.get(group) ?? 0;
        if (!count && (group === 'unknown' || group === 'onTime') && selected !== group)
          return null;
        return (
          <button
            key={group}
            data-pace={group}
            aria-pressed={group === selected}
            aria-label={paces[group] + ' ' + count}
            title={paces[group]}
            onClick={() => toggle(group === selected ? undefined : group)}
          >
            <i className="lr-swatch" />
            <span>{paces[group]}</span>
            <b>{count}</b>
          </button>
        );
      })}
    </div>
  );
}
