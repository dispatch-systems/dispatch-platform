import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Maximize, Minimize } from 'lucide-react';
import { ErrorBox, Header, Loading } from '../../../core/shell/frontend/ui/index.js';
import { useFleet, useRoute } from '../api/client.js';
import type { LiveRoutes, LiveStop } from '../api/index.js';
import { demo } from './demo.js';
import { Fleet, Legend, Summary } from './Fleet.js';
import { HoverStore } from './hover.js';
import { StopList } from './StopList.js';
import { RouteMap } from './map/RouteMap.js';
import { clockIn, matchesDriver, pace, stopState, type Pace, type StopTab } from './model.js';

function Board({ data }: { data: LiveRoutes }) {
  const [sample] = useState(() => (data.fixture ? demo(Date.now()) : null));
  const drivers = sample?.drivers ?? data.drivers;
  const [query, setQuery] = useState('');
  const [group, setGroup] = useState<Pace>();
  const [selection, setDriver] = useState<{ id?: string; opening: number }>({ opening: 0 });
  const [stopId, setStop] = useState<string>();
  const [tab, setTab] = useState<StopTab>();
  const [search, setSearch] = useState('');
  const [hover] = useState(() => new HoverStore());
  const driver = drivers.find((d) => d.id === selection.id);
  const detail = useRoute(sample ? undefined : driver?.id, data.intervalSeconds, selection.opening);
  const simulated = useMemo(
    () => (sample && driver ? sample.route(driver) : null),
    [sample, driver],
  );
  const route =
    simulated ?? (!detail.error && detail.data?.id === driver?.id ? detail.data : undefined);
  const stops = useMemo(() => route?.stops ?? [], [route]);
  const stop = useMemo(() => stops.find((s) => s.id === stopId), [stops, stopId]);
  const time = useMemo(() => clockIn(data.timezone), [data.timezone]);
  const normalizedQuery = query.trim().toLowerCase();
  const matching = useMemo(
    () => drivers.filter((d) => matchesDriver(d, normalizedQuery)),
    [drivers, normalizedQuery],
  );
  const visible = useMemo(
    () => matching.filter((d) => !group || pace(d) === group),
    [matching, group],
  );
  const state: StopTab = tab ?? (stops.some((s) => stopState(s) === 'left') ? 'left' : 'completed');

  const filter = useCallback(
    (value: StopTab | undefined, text: string) => {
      setTab(value);
      setSearch(text);
      setStop(undefined);
      hover.set(undefined);
    },
    [hover],
  );
  const chooseDriver = useCallback(
    (id?: string) => {
      setDriver((previous) => ({ id, opening: previous.opening + 1 }));
      filter(undefined, '');
    },
    [filter],
  );
  const chooseStop = useCallback(
    (s?: LiveStop) => {
      setStop(s?.id);
      hover.set(undefined);
    },
    [hover],
  );
  const fromMap = useCallback(
    (s: LiveStop) => {
      setSearch('');
      setTab((current) => (current === 'all' ? 'all' : stopState(s)));
      chooseStop(s);
    },
    [chooseStop],
  );
  const legend = useMemo(
    () => <Legend drivers={matching} selected={group} toggle={setGroup} />,
    [matching, group],
  );
  const activeTab = stop && !search && state !== 'all' ? stopState(stop) : state;
  return (
    <div className="lr-board" data-open={!!driver} data-stop={!!stop}>
      <div className="lr-list">
        <section className="lr-fleet" aria-label="Drivers" inert={!!driver} aria-hidden={!!driver}>
          <Fleet
            drivers={visible}
            empty={!drivers.length}
            time={time}
            search={query}
            onSearch={setQuery}
            hover={hover}
            choose={chooseDriver}
          />
        </section>
        {driver && (
          <section key={driver.id} className="lr-detail" aria-label="Driver stops">
            <Summary driver={driver} time={time} />
            {route ? (
              <StopList
                stops={stops}
                selected={stop}
                search={search}
                tab={activeTab}
                filter={filter}
                select={chooseStop}
                hover={hover}
                time={time}
              />
            ) : detail.error ? (
              <ErrorBox message={detail.error} />
            ) : (
              <Loading />
            )}
          </section>
        )}
      </div>
      <RouteMap
        fixture={!!sample}
        loading={detail.loading}
        drivers={visible}
        driver={driver}
        stops={stops}
        stop={stop}
        hover={hover}
        chooseDriver={chooseDriver}
        chooseStop={fromMap}
        legend={legend}
      />
    </div>
  );
}

export function LiveRoutesPage() {
  const fleet = useFleet();
  const root = useRef<HTMLDivElement>(null);
  const [full, setFull] = useState(false);
  const data = fleet.error ? undefined : fleet.data;
  useEffect(() => {
    const changed = () => setFull(document.fullscreenElement === root.current);
    const key = (event: KeyboardEvent) => {
      if (event.key === 'Escape' && !document.fullscreenElement) setFull(false);
    };
    document.addEventListener('fullscreenchange', changed);
    document.addEventListener('keydown', key);
    return () => {
      document.removeEventListener('fullscreenchange', changed);
      document.removeEventListener('keydown', key);
    };
  }, []);
  async function toggle() {
    if (full) {
      if (document.fullscreenElement === root.current) await document.exitFullscreen();
      setFull(false);
    } else {
      // iPhones without element fullscreen can still fill the app's viewport.
      try {
        await root.current?.requestFullscreen();
      } catch {
        setFull(true);
      }
    }
  }
  const action = full ? 'Exit full screen' : 'Full screen';
  return (
    <div className="live-routes" ref={root} data-full={full}>
      <Header title="Live Routes">
        {data?.updatedAt != null && (
          <span className="lr-update">Updated {clockIn(data.timezone)(data.updatedAt)}</span>
        )}
        <button
          className="lr-full"
          aria-label={action}
          title={action}
          onClick={() => void toggle()}
        >
          {full ? <Minimize size={16} /> : <Maximize size={16} />}
          <span>{action}</span>
        </button>
      </Header>
      {data ? (
        <Board data={data} key={String(data.fixture)} />
      ) : fleet.error ? (
        <ErrorBox message={fleet.error} />
      ) : (
        <Loading />
      )}
    </div>
  );
}
