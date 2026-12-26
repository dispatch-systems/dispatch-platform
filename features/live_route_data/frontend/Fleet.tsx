import { memo, useMemo, useState } from 'react';
import { ChevronDown, MapPinOff, Package, Smartphone, Truck } from 'lucide-react';
import { SearchInput } from '../../../core/shell/frontend/ui/index.js';
import type { LiveDriver } from '../api/index.js';
import { initials, pace, paceLabel, paces, valid, type Clock, type Pace } from './model.js';

function Progress({ driver: d }: { driver: LiveDriver }) {
  const percent = (n: number) => Math.max(0, Math.min(100, (n * 100) / Math.max(1, d.total))) + '%';
  return (
    <span className="lr-progress">
      <span style={{ width: percent(d.completed) }} />
      {d.delta != null && <i style={{ left: percent(d.completed - d.delta) }} />}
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
          <h2>{d.name}</h2>
          <div className="lr-meta">
            {d.route && <strong>{d.route}</strong>}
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
        <span className="lr-badge">{paceLabel(d)}</span>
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
          <b>{d.packages}</b> packages
        </span>
        <span>
          <b>{Math.max(0, d.packages - d.delivered - d.issues)}</b> left
        </span>
        {!!d.issues && <span className="lr-issue">{d.issues} not delivered</span>}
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
  hovered?: string;
  highlight: (id?: string) => void;
  choose: (id: string) => void;
};

const DriverRow = memo(function DriverRow({
  driver: d,
  hot,
  time,
  highlight,
  choose,
}: {
  driver: LiveDriver;
  hot: boolean;
  time: Clock;
  highlight: (id?: string) => void;
  choose: (id: string) => void;
}) {
  return (
    <button
      className="lr-driver lr-line"
      data-highlight={hot}
      onPointerEnter={() => highlight(d.id)}
      onPointerLeave={() => highlight()}
      onClick={() => choose(d.id)}
    >
      <Face driver={d} />
      <span className="lr-grow">
        <span className="lr-line">
          <b>{d.name}</b>
          {!valid(d.position) && <MapPinOff size={15} aria-label="Position unavailable" />}
          <span className="lr-finish">{d.finishAt != null && <>Finish {time(d.finishAt)}</>}</span>
        </span>
        <span className="lr-meta">
          {d.route && <strong>{d.route}</strong>}
          <Progress driver={d} />
          <span>
            {d.completed}/{d.total}
          </span>
          <span className="lr-badge">{paceLabel(d)}</span>
        </span>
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
  hovered,
  highlight,
  choose,
}: FleetProps) {
  const [closed, setClosed] = useState<Partial<Record<Pace, boolean>>>({});
  const grouped = useMemo(
    () =>
      (Object.keys(paces) as Pace[]).map((group) => ({
        group,
        rows: drivers
          .filter((d) => pace(d) === group)
          .sort((a, b) => (a.delta ?? 0) - (b.delta ?? 0)),
      })),
    [drivers],
  );
  return (
    <>
      <SearchInput
        type="search"
        label="Search drivers"
        placeholder="Search drivers"
        value={search}
        onChange={onSearch}
      />
      <div className="lr-scroll" key={search}>
        {grouped.map(({ group, rows }) => {
          if (!rows.length) return null;
          const open = !!search || !closed[group];
          return (
            <section className="lr-group" key={group} data-pace={group}>
              <button
                className="lr-group-label"
                aria-expanded={open}
                disabled={!!search}
                onClick={() => setClosed({ ...closed, [group]: open })}
              >
                <i className="lr-swatch" />
                {paces[group]}
                <span>{rows.length}</span>
                <ChevronDown size={15} />
              </button>
              <div className="lr-disclosure" inert={!open} aria-hidden={!open}>
                <div>
                  {rows.map((d) => (
                    <DriverRow
                      key={d.id}
                      driver={d}
                      hot={hovered === d.id}
                      time={time}
                      highlight={highlight}
                      choose={choose}
                    />
                  ))}
                </div>
              </div>
            </section>
          );
        })}
        {!drivers.length && (
          <div className="lr-empty">{empty ? 'No live routes' : 'No matching drivers'}</div>
        )}
      </div>
    </>
  );
});

const filters: Pace[] = ['ahead', 'behind', 'late', 'done', 'unknown'];

export function Legend({
  drivers,
  selected,
  toggle,
}: {
  drivers: LiveDriver[];
  selected?: Pace;
  toggle: (group?: Pace) => void;
}) {
  return (
    <div className="lr-legend" role="group" aria-label="Driver pace">
      {filters.map((group) => {
        const count = drivers.filter((d) => pace(d) === group).length;
        if (!count && group === 'unknown' && selected !== group) return null;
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
