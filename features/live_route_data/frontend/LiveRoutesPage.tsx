import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Maximize, Minimize } from 'lucide-react';
import { ErrorBox, Header, Loading } from '../../../core/shell/frontend/ui/index.js';
import { fetchStopDetails, type FleetView, useFleet, useRoute } from '../api/client.js';
import type { LiveParcelDetails, LiveStop } from '../api/index.js';
import { demo } from './demo.js';
import { Fleet, Legend, Summary } from './Fleet.js';
import { HoverStore } from './hover.js';
import { StopList } from './StopList.js';
import { RouteMap } from './map/RouteMap.js';
import { clockIn, matchesDriver, pace, stopState, type Pace, type StopTab } from './model.js';

function Board({ data, addressData }: { data: FleetView; addressData: boolean }) {
  const [sample] = useState(() => (data.fixture ? demo(Date.now()) : null));
  const drivers = sample?.drivers ?? data.drivers;
  const [query, setQuery] = useState('');
  const [group, setGroup] = useState<Pace>();
  const [selection, setDriver] = useState<{ id?: string; assignmentAt?: number; opening: number }>({
    opening: 0,
  });
  const [stopId, setStop] = useState<string>();
  const [tab, setTab] = useState<StopTab>();
  const [search, setSearch] = useState('');
  const [hover] = useState(() => new HoverStore());
  const [stopExtras, setStopExtras] = useState<{
    scope: string;
    byParcel: Record<string, LiveParcelDetails>;
    covered: Record<string, boolean>;
  }>({ scope: '', byParcel: {}, covered: {} });
  const [loadingStopId, setLoadingStopId] = useState<string>();
  const [hoverLoc, setHoverLoc] = useState<string>();
  const [lockedLoc, setLockedLoc] = useState<string>();
  const focusLoc = hoverLoc ?? lockedLoc;
  const driver = drivers.find(
    (d) => d.id === selection.id && d.assignmentAt === selection.assignmentAt,
  );
  const detail = useRoute(
    sample ? undefined : driver?.id,
    driver?.assignmentAt,
    data.updatedAt,
    selection.opening,
    data.active,
  );
  const simulated = useMemo(
    () => (sample && driver ? sample.route(driver) : null),
    [sample, driver],
  );
  const route =
    simulated ?? (!detail.error && detail.data?.id === driver?.id ? detail.data : undefined);
  const routeScope = route ? `${route.id}@${driver?.assignmentAt}@${route.cursor}` : '';
  const activeExtras = stopExtras.scope === routeScope ? stopExtras : null;
  const stops = useMemo(() => {
    const raw = route?.stops ?? [];
    if (!route || !activeExtras) return raw;
    return raw.map((s) => {
      let changed = false;
      const packages = s.packages.map((p) => {
        if (p.detailsLoaded) return p;
        const extra = activeExtras.byParcel[p.id];
        if (!extra) return p;
        changed = true;
        return {
          ...p,
          tote: p.tote ?? extra.tote,
          notes: p.notes.length ? p.notes : extra.notes,
          accessCodes: p.accessCodes.length ? p.accessCodes : extra.accessCodes,
          detailsLoaded: true,
        };
      });
      return changed ? { ...s, packages } : s;
    });
  }, [route, activeExtras]);
  const stop = useMemo(() => stops.find((s) => s.id === stopId), [stops, stopId]);
  const driverId = driver?.id;
  const assignment = driver?.assignmentAt;
  const needsStopFetch = Boolean(
    !sample &&
    driver &&
    stop &&
    routeScope &&
    stop.packages.some((p) => !p.detailsLoaded && !activeExtras?.covered[p.id]),
  );
  useEffect(() => {
    if (!needsStopFetch || !driverId || assignment === undefined || !stop) {
      setLoadingStopId(undefined);
      return;
    }
    const requestedIds = stop.packages.filter((p) => !p.detailsLoaded).map((p) => p.id);
    const controller = new AbortController();
    setLoadingStopId(stop.id);
    fetchStopDetails(driverId, stop.id, assignment, controller.signal)
      .then((res) => {
        if (controller.signal.aborted) return;
        setStopExtras((prev) => {
          const base =
            prev.scope === routeScope ? prev : { scope: routeScope, byParcel: {}, covered: {} };
          const byParcel = { ...base.byParcel };
          const covered = { ...base.covered };
          for (const id of requestedIds) covered[id] = true;
          for (const parcel of res.parcels) {
            byParcel[parcel.id] = parcel;
            covered[parcel.id] = true;
          }
          return { scope: routeScope, byParcel, covered };
        });
      })
      .catch(() => {})
      .finally(() => {
        if (!controller.signal.aborted) {
          setLoadingStopId((curr) => (curr === stop.id ? undefined : curr));
        }
      });
    return () => controller.abort();
  }, [needsStopFetch, driverId, assignment, stop, routeScope]);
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
  const prepare = useCallback(
    (id: string) => {
      if (sample || driver) return;
      const target = visible.find((d) => d.id === id);
      if (target) detail.prepare(target);
    },
    [sample, driver, visible, detail.prepare],
  );
  useEffect(() => {
    if (sample || driver) return;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const unsubscribe = hover.subscribe((id) => {
      clearTimeout(timer);
      if (id) timer = setTimeout(() => prepare(id), 250);
    });
    return () => {
      clearTimeout(timer);
      unsubscribe();
    };
  }, [sample, driver, hover, prepare]);
  const state: StopTab = tab ?? 'all';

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
      setDriver((previous) => ({
        id,
        assignmentAt: drivers.find((d) => d.id === id)?.assignmentAt,
        opening: previous.opening + 1,
      }));
      filter(undefined, '');
    },
    [drivers, filter],
  );
  const chooseStop = useCallback(
    (s?: LiveStop) => {
      // Suppress retries only while this stop stays open. A partial response is
      // eligible again on the next open, without losing any successful lookups.
      setStopExtras((prev) => ({ ...prev, covered: {} }));
      setStop(s?.id);
      setHoverLoc(undefined);
      setLockedLoc(undefined);
      hover.set(undefined);
    },
    [hover],
  );
  const toggleLoc = useCallback((key: string) => {
    setLockedLoc((curr) => (curr === key ? undefined : key));
  }, []);
  const fromMap = useCallback(
    (s: LiveStop) => {
      setSearch('');
      setTab((current) => ((current ?? 'all') === 'all' ? 'all' : stopState(s)));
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
            prepare={prepare}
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
                loadingStopId={loadingStopId}
                focusLoc={focusLoc}
                onHoverLoc={setHoverLoc}
                onToggleLoc={toggleLoc}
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
        houseNumbersVersion={data.houseNumbersVersion}
        addressData={addressData}
        loading={detail.loading}
        drivers={visible}
        driver={driver}
        stops={stops}
        stop={stop}
        focusLoc={focusLoc}
        onHoverLoc={setHoverLoc}
        onToggleLoc={toggleLoc}
        hover={hover}
        prepare={prepare}
        chooseDriver={chooseDriver}
        chooseStop={fromMap}
        legend={legend}
      />
    </div>
  );
}

export function LiveRoutesPage({ addressData }: { addressData: boolean }) {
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
        <Board addressData={addressData} data={data} key={String(data.fixture)} />
      ) : fleet.error ? (
        <ErrorBox message={fleet.error} />
      ) : (
        <Loading />
      )}
    </div>
  );
}
