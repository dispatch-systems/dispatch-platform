import { memo, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import { ArrowLeft, Minus, Plus, Scan, Package } from 'lucide-react';
import { Map as MapLibreMap } from 'maplibre-gl';
import type { VectorSourceSpecification } from 'maplibre-gl';
import type { LiveDriver, LivePoint, LiveStop } from '../../api/index.js';
import { initials, pace, paceLabel, stopState, valid } from '../model.js';
import { focus, moveCamera, type CameraTarget } from './camera.js';
import { emptyStyle, streetStyle } from './style.js';
import { sampleBounds, tileSource, transformTileRequest } from './tiles.js';

type MarkerItem =
  | {
      kind: 'driver';
      key: string;
      id: string;
      lngLat: [number, number];
      driver: LiveDriver;
      selected: boolean;
    }
  | {
      kind: 'stop';
      key: string;
      id: string;
      lngLat: [number, number];
      stop: LiveStop;
      state: ReturnType<typeof stopState>;
    };

type FleetCamera = CameraTarget & {
  key: 'overview' | 'fleet';
  width: number;
  height: number;
};

type Props = {
  fixture: boolean;
  loading: boolean;
  drivers: LiveDriver[];
  driver?: LiveDriver;
  stops: LiveStop[];
  stop?: LiveStop;
  hovered?: string;
  highlight: (id?: string) => void;
  chooseDriver: (id?: string) => void;
  chooseStop: (stop: LiveStop) => void;
  legend: ReactNode;
};

type MarkerRowProps = {
  item: MarkerItem;
  active: boolean;
  hot: boolean;
  highlight: (id?: string) => void;
  chooseDriver: (id?: string) => void;
  chooseStop: (stop: LiveStop) => void;
};

const MarkerNode = memo(function MarkerNode({
  item,
  active,
  hot,
  highlight,
  chooseDriver,
  chooseStop,
}: MarkerRowProps) {
  if (item.kind === 'driver') {
    const d = item.driver;
    const title = [d.name, d.route, paceLabel(d)].filter(Boolean).join(' · ');
    const priority = item.selected ? 5 : hot ? 8 : 1;
    const face = (
      <span className="lr-dot lr-initials" data-pace={pace(d)}>
        {initials(d.name)}
      </span>
    );
    return (
      <div className="lr-marker" style={{ zIndex: priority }}>
        {item.selected ? (
          <span aria-label={d.name} className="lr-van">
            {face}
          </span>
        ) : (
          <button
            type="button"
            aria-label={title}
            onClick={() => chooseDriver(d.id)}
            onPointerEnter={() => highlight(d.id)}
            onPointerLeave={() => highlight()}
          >
            {face}
            {hot && <span className="lr-tip">{title}</span>}
          </button>
        )}
      </div>
    );
  }

  const s = item.stop;
  const title = [s.number, s.address].filter(Boolean).join(' · ');
  const priority = hot
    ? 8
    : active
      ? 7
      : item.state === 'issue'
        ? 4
        : item.state === 'left'
          ? 3
          : 2;
  return (
    <div className="lr-marker" style={{ zIndex: priority }}>
      <button
        type="button"
        aria-label={'Stop ' + title}
        aria-pressed={active}
        onPointerEnter={() => highlight(s.id)}
        onPointerLeave={() => highlight()}
        onClick={() => chooseStop(s)}
      >
        <span className="lr-dot lr-number" data-state={item.state}>
          {s.number}
        </span>
        {(hot || active) && (
          <span className="lr-tip">
            <span>{title}</span>
            <Package size={13} />
            {s.packages.length}
          </span>
        )}
      </button>
    </div>
  );
});

const darkTheme = () => document.documentElement.dataset.theme === 'dark';

function positionTip(node: HTMLElement, x: number, y: number, width: number, height: number) {
  node.dataset.below = String(y < 94 || (width < 540 && y < height - 82));
  node.dataset.side = x > 268 ? 'left' : x < width - 268 ? 'right' : '';
  node.style.setProperty('--tip-offset', Math.max(118 - x, Math.min(width - 118 - x, 0)) + 'px');
}

// The WebGL scene, interaction handlers and camera survive selection, polls and list changes.
export const RouteMap = memo(function RouteMap({
  fixture,
  loading,
  drivers,
  driver,
  stops,
  stop,
  hovered,
  highlight,
  chooseDriver,
  chooseStop,
  legend,
}: Props) {
  const target = useRef<HTMLDivElement>(null);
  const map = useRef<MapLibreMap | null>(null);
  const sourceRef = useRef<VectorSourceSpecification | null>(null);
  const [overlay] = useState(() => {
    const el = document.createElement('div');
    el.className = 'lr-overlay';
    return el;
  });
  const [failed, setFailed] = useState(false);
  const [retry, setRetry] = useState(0);
  const last = useRef<string>(undefined);
  const fleetCamera = useRef<FleetCamera>(undefined);
  const pendingCamera = useRef<CameraTarget>(undefined);

  const items = useMemo<MarkerItem[]>(() => {
    const list: MarkerItem[] = [];
    for (const d of driver ? [driver] : drivers) {
      if (!valid(d.position)) continue;
      list.push({
        kind: 'driver',
        key: 'd' + d.id,
        id: d.id,
        lngLat: [d.position.longitude, d.position.latitude],
        driver: d,
        selected: !!driver,
      });
    }
    for (const s of stops) {
      if (!valid(s.position)) continue;
      list.push({
        kind: 'stop',
        key: 's' + s.id,
        id: s.id,
        lngLat: [s.position.longitude, s.position.latitude],
        stop: s,
        state: stopState(s),
      });
    }
    return list;
  }, [drivers, driver, stops]);

  const fitted = useMemo<(LivePoint | null)[]>(
    () =>
      driver ? [driver.position, ...stops.map((s) => s.position)] : drivers.map((d) => d.position),
    [driver, drivers, stops],
  );

  const itemsRef = useRef(items);
  itemsRef.current = items;
  const tipIdsRef = useRef<{ hovered?: string; stopId?: string; hasDriver: boolean }>({
    hovered,
    stopId: stop?.id,
    hasDriver: !!driver,
  });
  tipIdsRef.current = { hovered, stopId: stop?.id, hasDriver: !!driver };

  const highlightRef = useRef(highlight);
  highlightRef.current = highlight;
  const syncRef = useRef<(forceFull: boolean) => void>(() => {});
  const syncTipsRef = useRef<() => void>(() => {});

  useLayoutEffect(() => {
    const container = target.current!;
    const scene = new MapLibreMap({
      container,
      style: emptyStyle(darkTheme()),
      attributionControl: false,
      dragRotate: false,
      pitchWithRotate: false,
      touchPitch: false,
      renderWorldCopies: false,
      minZoom: 1,
      maxZoom: 20,
      maxBounds: fixture ? sampleBounds : undefined,
      center: fixture ? [-116.39, 43.618] : [0, 0],
      zoom: fixture ? 13 : 1,
      transformRequest: transformTileRequest,
    });
    scene.touchZoomRotate.disableRotation();
    map.current = scene;
    scene.getCanvasContainer().append(overlay);

    let width = container.clientWidth;
    let height = container.clientHeight;
    let lastStopSize = '';
    let anchor: { zoom: number; lngLat: [number, number]; x: number; y: number } | null = null;
    let panDx = 0;
    let panDy = 0;
    let baseX: number[] = [];
    let baseY: number[] = [];
    let culled: boolean[] = [];
    let hasCulled = false;

    const indexById = new Map<string, number>();
    const rebuildIndex = (list: MarkerItem[]) => {
      indexById.clear();
      for (let i = 0; i < list.length; i++) {
        const item = list[i]!;
        if (item.kind === 'stop' || !item.selected) indexById.set(item.id, i);
      }
    };

    const hasTip = (item: MarkerItem) => {
      const t = tipIdsRef.current;
      if (item.kind === 'driver') return !t.hasDriver && t.hovered === item.id;
      return t.stopId === item.id || t.hovered === item.id;
    };

    const syncTipId = (id: string | undefined) => {
      if (!id || !width || !height) return;
      const i = indexById.get(id);
      if (i == null) return;
      const node = overlay.children[i] as HTMLElement | undefined;
      if (!node) return;
      if (culled[i]) {
        culled[i] = false;
        node.style.visibility = '';
      }
      positionTip(node, (baseX[i] ?? 0) + panDx, (baseY[i] ?? 0) + panDy, width, height);
    };

    const syncTips = () => {
      const t = tipIdsRef.current;
      syncTipId(t.stopId);
      if (t.hovered && t.hovered !== t.stopId) syncTipId(t.hovered);
    };

    const sync = (forceFull: boolean) => {
      if (!width || !height) {
        width = container.clientWidth;
        height = container.clientHeight;
        if (!width || !height) return;
      }
      const zoom = scene.getZoom();
      const stopSize = zoom < 13.5 ? '17px' : zoom < 15 ? '21px' : zoom < 17 ? '25px' : '27px';
      if (stopSize !== lastStopSize) {
        lastStopSize = stopSize;
        overlay.style.setProperty('--stop-size', stopSize);
      }
      const list = itemsRef.current;
      if (
        !forceFull &&
        anchor &&
        !hasCulled &&
        Math.abs(zoom - anchor.zoom) < 1e-6 &&
        baseX.length === list.length
      ) {
        const shifted = scene.project(anchor.lngLat);
        panDx = shifted.x - anchor.x;
        panDy = shifted.y - anchor.y;
        overlay.style.transform = 'translate3d(' + panDx + 'px,' + panDy + 'px,0)';
        syncTips();
        return;
      }

      if (panDx !== 0 || panDy !== 0) {
        panDx = 0;
        panDy = 0;
        overlay.style.transform = '';
      }
      const center = scene.getCenter();
      const centerLngLat: [number, number] = [center.lng, center.lat];
      const centerPixel = scene.project(centerLngLat);
      anchor = { zoom, lngLat: centerLngLat, x: centerPixel.x, y: centerPixel.y };

      if (baseX.length !== list.length || forceFull) {
        if (baseX.length !== list.length) {
          baseX = new Array<number>(list.length);
          baseY = new Array<number>(list.length);
          culled = new Array<boolean>(list.length).fill(false);
        }
        rebuildIndex(list);
      }
      hasCulled = false;

      for (let i = 0; i < list.length; i++) {
        const item = list[i]!;
        const node = overlay.children[i] as HTMLElement | undefined;
        if (!node) continue;
        const pixel = scene.project(item.lngLat);
        baseX[i] = pixel.x;
        baseY[i] = pixel.y;
        const tip = hasTip(item);
        const offscreen =
          !forceFull &&
          !tip &&
          (pixel.x < -64 || pixel.x > width + 64 || pixel.y < -64 || pixel.y > height + 64);
        if (offscreen) {
          if (!culled[i]) {
            culled[i] = true;
            node.style.visibility = 'hidden';
          }
          hasCulled = true;
          continue;
        }
        if (culled[i]) {
          culled[i] = false;
          node.style.visibility = '';
        }
        node.style.transform = 'translate3d(' + pixel.x + 'px,' + pixel.y + 'px,0)';
        if (tip) positionTip(node, pixel.x, pixel.y, width, height);
      }
    };

    syncRef.current = sync;
    syncTipsRef.current = syncTips;

    // A native click can follow a drag when the same dot stays under the pointer.
    let dragged = false;
    const start = () => {
      dragged = false;
    };
    const guard = (e: MouseEvent) => {
      if (dragged && e.detail > 0) e.stopPropagation();
    };
    const blockDblClick = (e: MouseEvent) => {
      e.stopPropagation();
    };
    const cancelPending = () => {
      pendingCamera.current = undefined;
    };
    const onMove = () => sync(false);
    const onSettle = () => {
      pendingCamera.current = undefined;
      sync(true);
    };
    const onResize = () => {
      width = container.clientWidth;
      height = container.clientHeight;
      sync(true);
    };

    overlay.addEventListener('pointerdown', start);
    overlay.addEventListener('click', guard, true);
    overlay.addEventListener('dblclick', blockDblClick);
    scene.on('dragstart', () => {
      dragged = true;
      overlay.dataset.dragging = 'true';
      highlightRef.current();
      cancelPending();
    });
    scene.on('dragend', () => {
      delete overlay.dataset.dragging;
    });
    scene.on('wheel', cancelPending);
    scene.on('touchstart', cancelPending);
    scene.on('dblclick', cancelPending);
    scene.on('move', onMove);
    scene.on('moveend', onSettle);
    scene.on('resize', onResize);

    const observer = new MutationObserver(() => {
      if (sourceRef.current) {
        scene.setStyle(streetStyle(darkTheme(), sourceRef.current), { diff: true });
      } else {
        scene.setStyle(emptyStyle(darkTheme()));
      }
    });
    observer.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ['data-theme'],
    });

    sync(true);
    return () => {
      observer.disconnect();
      overlay.removeEventListener('pointerdown', start);
      overlay.removeEventListener('click', guard, true);
      overlay.removeEventListener('dblclick', blockDblClick);
      overlay.remove();
      scene.remove();
      map.current = null;
      sourceRef.current = null;
      last.current = undefined;
      fleetCamera.current = undefined;
      pendingCamera.current = undefined;
      syncRef.current = () => {};
      syncTipsRef.current = () => {};
    };
  }, [fixture, overlay]);

  useEffect(() => {
    const scene = map.current;
    if (!scene) return;
    const controller = new AbortController();
    const onError = (event: { error?: unknown }) => {
      if (!controller.signal.aborted && event.error) setFailed(true);
    };
    scene.on('error', onError);
    void tileSource(fixture, controller.signal)
      .then((source) => {
        if (controller.signal.aborted) return;
        sourceRef.current = source;
        scene.setStyle(streetStyle(darkTheme(), source));
      })
      .catch(() => {
        if (!controller.signal.aborted) setFailed(true);
      });
    return () => {
      controller.abort();
      scene.off('error', onError);
    };
  }, [fixture, retry]);

  // Re-sync marker positions only when the actual marker list changes, not on hover.
  useLayoutEffect(() => {
    syncRef.current(true);
  }, [items]);

  // Update tooltip edge-flip only on the 1-2 active/hovered markers.
  useLayoutEffect(() => {
    syncTipsRef.current();
  }, [hovered, stop?.id, driver]);

  useLayoutEffect(() => {
    // Fit once per navigation, leaving the dispatcher's camera alone on refresh.
    const key = driver ? JSON.stringify([driver.id, stop?.id, !!stops.length]) : 'fleet';
    const scene = map.current;
    if (!scene) return;
    const container = scene.getContainer();
    const width = container.clientWidth;
    const height = container.clientHeight;
    if (!width || !height || loading || last.current === key) return;
    const hasPoints = fitted.some(valid);
    const saved = fleetCamera.current;
    if (!driver && saved && drivers.length) {
      fleetCamera.current = undefined;
      // Mapped stops can arrive before GPS. Returning to the overview must
      // never count as fitting the first driver positions.
      const firstFit = saved.key === 'overview' && hasPoints;
      if (!firstFit && saved.width === width && saved.height === height) {
        pendingCamera.current = moveCamera(scene, saved, 490);
        last.current = saved.key;
        return;
      }
    } else if (!hasPoints && last.current !== undefined) {
      // Keep the current camera through empty polls.
      return;
    }
    if (driver && (last.current === 'overview' || last.current === 'fleet')) {
      // Opening a route cancels any fleet fit in progress. Save its destination
      // before that happens. Manual navigation cancels the fit and clears it.
      const center = scene.getCenter();
      const camera = pendingCamera.current ?? {
        center: [center.lng, center.lat] as [number, number],
        zoom: scene.getZoom(),
      };
      fleetCamera.current = { key: last.current, width, height, ...camera };
    }
    const selected = stop?.position;
    const single = !!selected && valid(selected);
    pendingCamera.current = focus(
      scene,
      single ? [selected] : fitted,
      single,
      last.current !== undefined,
    );
    last.current = hasPoints ? key : 'overview';
  }, [drivers.length, driver, stop, stops, fitted, loading]);

  function zoom(by: number) {
    const scene = map.current;
    if (!scene) return;
    const targetZoom = Math.max(1, Math.min(20, scene.getZoom() + by));
    const center = scene.getCenter();
    pendingCamera.current = moveCamera(
      scene,
      { center: [center.lng, center.lat], zoom: targetZoom },
      240,
    );
  }

  return (
    <section className="lr-map" aria-label="Route map">
      <div className="lr-map-target" ref={target} tabIndex={0} aria-label="Map" />
      {createPortal(
        items.map((item) => (
          <MarkerNode
            key={item.key}
            item={item}
            active={item.kind === 'stop' && stop?.id === item.id}
            hot={hovered === item.id && (item.kind === 'stop' || !item.selected)}
            highlight={highlight}
            chooseDriver={chooseDriver}
            chooseStop={chooseStop}
          />
        )),
        overlay,
      )}
      <div className="lr-map-top">
        {driver ? (
          <button type="button" className="lr-back" onClick={() => chooseDriver()}>
            <ArrowLeft size={16} />
            All drivers
          </button>
        ) : (
          legend
        )}
      </div>
      {failed && (
        <button
          className="lr-retry"
          onClick={() => {
            setFailed(false);
            setRetry((n) => n + 1);
          }}
        >
          Reload map
        </button>
      )}
      <div className="lr-tools">
        <button
          title="Fit map"
          aria-label="Fit map"
          onClick={() => {
            if (map.current) pendingCamera.current = focus(map.current, fitted, false, true);
          }}
        >
          <Scan />
        </button>
        <button title="Zoom in" aria-label="Zoom in" onClick={() => zoom(1)}>
          <Plus />
        </button>
        <button title="Zoom out" aria-label="Zoom out" onClick={() => zoom(-1)}>
          <Minus />
        </button>
      </div>
      <div className="lr-credit">
        <a href="https://openfreemap.org" rel="noreferrer" target="_blank">
          OpenFreeMap
        </a>{' '}
        ·{' '}
        <a href="https://openmaptiles.org" rel="noreferrer" target="_blank">
          © OpenMapTiles
        </a>{' '}
        ·{' '}
        <a href="https://www.openstreetmap.org/copyright" rel="noreferrer" target="_blank">
          © OpenStreetMap
        </a>
      </div>
    </section>
  );
});
