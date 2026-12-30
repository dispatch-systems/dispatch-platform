import {
  useCallback,
  useDeferredValue,
  useEffect,
  useMemo,
  useState,
  useSyncExternalStore,
} from 'react';
import { ArrowDown, ArrowUp, ArrowUpDown, ChevronDown, Search, X } from 'lucide-react';
import { holdAddress } from '../../../../../core/shell/frontend/runtime/holds.js';
import {
  LeaveGuards,
  leaving,
  type Guards,
} from '../../../../../core/shell/frontend/runtime/leave.js';
import { useUpdateState } from '../../../../../core/shell/frontend/runtime/navigation-state.js';
import { DataState, Empty, SortHeader } from '../../../../../core/shell/frontend/ui/index.js';
import { time, timeOfDay } from '../../../../../core/shell/frontend/lib/format.js';
import { dateFormatter } from '../../../../../core/shell/frontend/lib/date-format.js';
import { localDate } from '../../../../../core/shell/frontend/lib/day.js';
import type { WorkHours } from '../../../api/index.js';
import { useWorkHours } from '../../../api/client.js';
import { timecardDate } from '../../timecard-format.js';
import { compare, orders, project, type Order, type Plan, type Sort } from './hours.js';
import { PlannedStart } from './PlannedStart.js';
import { DriverRow } from './DriverRow.js';
import './work-hours.css';

const columns = [
  ['name', 'Driver'],
  ['total', '7 days / 60h'],
  ['start', 'Clock in'],
  ['capacity', 'Max today'],
  ['due', 'Clock out by'],
] as const;

function subscribe(notify: () => void) {
  let timer: ReturnType<typeof setTimeout>;
  const tick = () => {
    clearTimeout(timer);
    if (document.hidden) return;
    notify();
    timer = setTimeout(tick, 60000 - (Date.now() % 60000));
  };
  tick();
  document.addEventListener('visibilitychange', tick);
  return () => {
    clearTimeout(timer);
    document.removeEventListener('visibilitychange', tick);
  };
}
const currentMinute = () => Math.floor(Date.now() / 60000);

type Page = { timezone: string; guards: Guards };

export function WorkHoursPage({ today, timezone, guards }: Page & { today: string }) {
  const { data, error, refresh } = useWorkHours(today);
  useEffect(() => holdAddress((then) => leaving(guards, then)), [guards]);
  return (
    <LeaveGuards value={guards}>
      <DataState data={data} error={error} retry={refresh}>
        {(hours) => <DailyList data={hours} timezone={timezone} guards={guards} />}
      </DataState>
    </LeaveGuards>
  );
}

function DailyList({ data, timezone, guards }: Page & { data: WorkHours }) {
  const [plan, setPlan] = useUpdateState<Plan>('work-hours-' + data.date, {
    group: null,
    starts: {},
  });
  const [everyone, setEveryone] = useState(false);
  const [sort, setSort] = useState<Sort>({ key: 'risk', descending: false });
  const [query, setQuery] = useState<string | null>(null);
  const [open, setOpen] = useState<string | null>(null);
  const search = useDeferredValue(query?.trim().toLowerCase() ?? '');
  const minute = useSyncExternalStore(subscribe, currentMinute);
  const all = everyone || !data.scheduleAvailable;
  // Keep settled and planned rows referentially stable when the active clocks tick.
  const base = useMemo(
    () =>
      data.drivers.map((d) =>
        d.runningSince === null ? project(d, plan, 0, data.clockChanges) : d,
      ),
    [data, plan],
  );
  const rows = useMemo(
    () =>
      base.map((row) => ('driver' in row ? row : project(row, plan, minute, data.clockChanges))),
    [base, plan, minute, data.clockChanges],
  );
  const [hour, min] = dateFormatter('en-GB', {
    timeZone: timezone,
    hourCycle: 'h23',
    hour: '2-digit',
    minute: '2-digit',
  })
    .format(minute * 60000)
    .split(':');
  const localMinute = Number(hour) * 60 + Number(min);
  const scheduled = rows.filter((r) => r.scheduled).length;
  const visible = useMemo(
    () =>
      rows
        .filter(
          (r) => (all || r.scheduled) && (!search || r.driver.name.toLowerCase().includes(search)),
        )
        .sort((a, b) => compare(a, b, sort)),
    [rows, all, search, sort],
  );
  const setStart = useCallback(
    (id: string, minute: number | null) => {
      setPlan((previous) => {
        const starts = { ...previous.starts };
        if (minute === null) delete starts[id];
        else starts[id] = minute;
        return { ...previous, starts };
      });
    },
    [setPlan],
  );
  const toggle = useCallback((id: string) => setOpen((was) => (id === was ? null : id)), []);
  const choose = (key: Order, reverse = false) =>
    setSort((previous) => ({
      key,
      descending: reverse && previous.key === key ? !previous.descending : key === 'total',
    }));
  const synced = data.collectedAt;
  return (
    <section className="work-hours" aria-label="Work Hours">
      <div className="wh-heading wh-line">
        <div className="wh-title">
          <h2>Today’s hours</h2>
          <span className="wh-date">{timecardDate(data.date)}</span>
          {synced && (
            <small className="wh-read" title={time(synced, timezone)}>
              Paycom ·{' '}
              {localDate(timezone, new Date(synced)) === data.date
                ? timeOfDay(synced, timezone)
                : time(synced, timezone)}
            </small>
          )}
        </div>
        {scheduled > 0 && (
          <div className="wh-plan">
            <span>Planned clock-in</span>
            <PlannedStart
              changes={data.clockChanges}
              group={plan.group}
              onSet={(group) => setPlan((prev) => ({ ...prev, group }))}
            />
          </div>
        )}
      </div>
      <div className="wh-line wh-tools">
        <div role="group" className="wh-filter" aria-label="Show drivers">
          <button
            aria-pressed={!all}
            disabled={!data.scheduleAvailable}
            onClick={() => leaving(guards, () => setEveryone(false))}
          >
            Scheduled today <span>{data.scheduleAvailable ? scheduled : '—'}</span>
          </button>
          <button aria-pressed={all} onClick={() => setEveryone(true)}>
            All drivers <span>{rows.length}</span>
          </button>
        </div>
        <div className="wh-actions">
          <label className="wh-sort">
            <ArrowUpDown size={14} />
            <span>{orders[sort.key]}</span>
            <ChevronDown size={14} />
            <select
              aria-label="Sort drivers"
              value={sort.key}
              onChange={(event) => choose(event.target.value as Order)}
            >
              {Object.entries(orders).map(([key, label]) => (
                <option key={key} value={key}>
                  {label}
                </option>
              ))}
            </select>
          </label>
          <button
            className="icon-button"
            aria-label={query === null ? 'Search drivers' : 'Close search'}
            aria-expanded={query !== null}
            onClick={() => setQuery(query === null ? '' : null)}
          >
            {query === null ? <Search size={16} /> : <X size={16} />}
          </button>
        </div>
      </div>
      {query !== null && (
        <label className="search wh-search">
          <Search size={15} />
          <input
            type="search"
            aria-label="Driver name"
            placeholder="Search drivers"
            value={query}
            onChange={(e) => {
              const next = e.target.value;
              leaving(guards, () => setQuery(next));
            }}
            ref={focusSearch}
            onKeyDown={(event) => {
              if (event.key === 'Escape') setQuery(null);
            }}
          />
        </label>
      )}
      {!visible.length ? (
        <Empty
          title={search ? 'No matching drivers' : all ? 'No drivers' : 'No drivers scheduled today'}
        />
      ) : (
        <table className="wh-table" aria-label="Rolling seven-day work hours">
          <thead>
            <tr>
              {columns.map(([key, label]) => (
                <SortHeader
                  key={key}
                  scope="col"
                  headerClassName={'wh-' + key}
                  direction={sort.key === key ? (sort.descending ? 'desc' : 'asc') : undefined}
                  onSort={() => choose(key, true)}
                  indicator={
                    sort.key !== key ? null : sort.descending ? (
                      <ArrowDown size={13} />
                    ) : (
                      <ArrowUp size={13} />
                    )
                  }
                >
                  {label}
                  {key === 'name' && <span className="wh-mobile"> · 7 days</span>}
                </SortHeader>
              ))}
            </tr>
          </thead>
          <tbody>
            {visible.map((row) => (
              <DriverRow
                key={row.driver.id}
                row={row}
                date={data.date}
                group={plan.group}
                checkStart={
                  row.driver.clockIn === null && row.due !== null && row.due <= localMinute
                }
                expanded={open === row.driver.id}
                toggle={toggle}
                setStart={setStart}
              />
            ))}
          </tbody>
        </table>
      )}
    </section>
  );
}

function focusSearch(input: HTMLInputElement | null) {
  input?.focus();
}
