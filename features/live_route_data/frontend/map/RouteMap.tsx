import { useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import { ArrowLeft, Minus, Plus, Scan, Package } from 'lucide-react';
import Map from 'ol/Map.js';
import View from 'ol/View.js';
import { zoomByDelta } from 'ol/interaction/Interaction.js';
import { defaults } from 'ol/interaction/defaults.js';
import { easeOut } from 'ol/easing.js';
import type { LiveDriver, LivePoint, LiveStop } from '../../api/index.js';
import { initials, pace, paceLabel, stopState, valid } from '../model.js';
import { duration, focus, project } from './camera.js';
import { streets, sampleExtent } from './tiles.js';

type Marker = {
  key: string;
  position: LivePoint;
  content: ReactNode;
  priority: number;
  tip: boolean;
};
type FleetCamera = {
  key: 'overview' | 'fleet';
  center: number[];
  resolution: number;
  size: number[];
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

function markers({
  drivers,
  driver,
  stops,
  stop,
  hovered,
  highlight,
  chooseDriver,
  chooseStop,
}: Props) {
  const dots: Marker[] = [];
  for (const d of driver ? [driver] : drivers) {
    if (!valid(d.position)) continue;
    const title = [d.name, d.route, paceLabel(d)].filter(Boolean).join(' · ');
    const face = (
      <span className="lr-dot lr-initials" data-pace={pace(d)}>
        {initials(d.name)}
      </span>
    );
    dots.push({
      key: 'd' + d.id,
      tip: !driver && hovered === d.id,
      position: d.position,
      priority: driver ? 5 : hovered === d.id ? 8 : 1,
      content: driver ? (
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
          {hovered === d.id && <span className="lr-tip">{title}</span>}
        </button>
      ),
    });
  }
  for (const s of stops) {
    if (!valid(s.position)) continue;
    const active = stop?.id === s.id,
      hover = hovered === s.id;
    const state = stopState(s);
    const title = [s.number, s.address].filter(Boolean).join(' · ');
    dots.push({
      key: 's' + s.id,
      tip: active || hover,
      position: s.position,
      priority: hover ? 8 : active ? 7 : state === 'issue' ? 4 : state === 'left' ? 3 : 2,
      content: (
        <button
          type="button"
          aria-label={'Stop ' + title}
          aria-pressed={active}
          onPointerEnter={() => highlight(s.id)}
          onPointerLeave={() => highlight()}
          onClick={() => chooseStop(s)}
        >
          <span className="lr-dot lr-number" data-state={state}>
            {s.number}
          </span>
          {(hover || active) && (
            <span className="lr-tip">
              <span>{title}</span>
              <Package size={13} />
              {s.packages.length}
            </span>
          )}
        </button>
      ),
    });
  }
  return dots;
}

function centerPoints({ driver, drivers, stops }: Props) {
  return driver
    ? [driver.position, ...stops.map((s) => s.position)]
    : drivers.map((d) => d.position);
}

// The layer, interaction handlers and camera survive selection, polls and list changes.
export function RouteMap(props: Props) {
  const { fixture, drivers, driver, stop, chooseDriver, legend, loading, stops } = props;
  const target = useRef<HTMLDivElement>(null);
  const map = useRef<Map | null>(null);
  const [overlay] = useState(() => document.createElement('div'));
  const [failed, setFailed] = useState(false);
  const [retry, setRetry] = useState(0);
  const last = useRef<string>(undefined);
  const fleetCamera = useRef<FleetCamera>(undefined);
  const dots = markers(props);
  const fitted = centerPoints(props);
  useLayoutEffect(() => {
    const scene = new Map({
      target: target.current!,
      controls: [],
      interactions: defaults({
        altShiftDragRotate: false,
        pinchRotate: false,
        zoomDuration: duration(230),
      }),
      view: new View({
        enableRotation: false,
        minZoom: 2,
        maxZoom: 21,
        extent: fixture ? sampleExtent : undefined,
        center: fixture ? project({ longitude: -116.39, latitude: 43.618 }) : [0, 0],
        zoom: fixture ? 14 : 2,
      }),
    });
    map.current = scene;
    scene.getOverlayContainer()!.append(overlay);
    // A native click can follow a drag when the same dot stays under the pointer.
    let dragged = false;
    const start = () => {
      dragged = false;
    };
    const guard = (e: MouseEvent) => {
      if (dragged && e.detail > 0) e.stopPropagation();
    };
    overlay.addEventListener('pointerdown', start);
    overlay.addEventListener('click', guard, true);
    scene.on('pointerdrag', () => {
      dragged = true;
    });
    scene.on('dblclick', (e) => {
      if (e.originalEvent.target instanceof Node && overlay.contains(e.originalEvent.target))
        e.stopPropagation();
    });
    scene.renderSync();
    return () => {
      overlay.removeEventListener('pointerdown', start);
      overlay.removeEventListener('click', guard, true);
      overlay.remove();
      scene.dispose();
      map.current = null;
      last.current = undefined;
      fleetCamera.current = undefined;
    };
  }, [fixture, overlay]);

  useLayoutEffect(() => {
    const scene = map.current!;
    const controller = new AbortController();
    void streets(fixture, controller.signal, setFailed)
      .then((layer) => {
        if (!controller.signal.aborted) scene.addLayer(layer);
      })
      .catch(() => {
        if (!controller.signal.aborted) setFailed(true);
      });
    return () => {
      controller.abort();
      scene.getLayers().clear();
    };
  }, [fixture, retry]);

  useLayoutEffect(() => {
    const scene = map.current!;
    const projected = dots.map((dot) => project(dot.position));
    // OpenLayers' render transform includes fractional zoom, drag and interrupted flights.
    // Place the centers in that same frame, without easing or collision offsets of their own.
    const draw = () => {
      const view = scene.getView();
      const size = scene.getSize();
      const zoom = view.getZoom() ?? 0;
      overlay.style.setProperty(
        '--stop-size',
        zoom < 14.5 ? '17px' : zoom < 16 ? '21px' : zoom < 18 ? '25px' : '27px',
      );
      projected.forEach((point, i) => {
        const node = overlay.children[i] as HTMLElement;
        const pixel = scene.getPixelFromCoordinate(point);
        if (!node || !pixel || !size) return;
        const x = pixel[0]!,
          y = pixel[1]!;
        node.style.transform = 'translate(' + x + 'px,' + y + 'px)';
        if (!dots[i]?.tip) return;
        node.dataset.below = String(y < 94 || (size[0]! < 540 && y < size[1]! - 82));
        node.dataset.side = x > 268 ? 'left' : x < size[0]! - 268 ? 'right' : '';
        node.style.setProperty(
          '--tip-offset',
          Math.max(118 - x, Math.min(size[0]! - 118 - x, 0)) + 'px',
        );
      });
    };
    scene.on('postrender', draw);
    draw();
    return () => scene.un('postrender', draw);
  }, [dots, overlay]);

  useLayoutEffect(() => {
    // Fit once per navigation, leaving the dispatcher's camera alone on refresh.
    const key = driver ? JSON.stringify([driver.id, stop?.id, !!stops.length]) : 'fleet';
    const scene = map.current!;
    const view = scene.getView();
    const size = scene.getSize();
    if (!size?.[0] || !size[1] || loading || last.current === key) return;
    const hasPoints = fitted.some(valid);
    const saved = fleetCamera.current;
    if (!driver && saved && drivers.length) {
      fleetCamera.current = undefined;
      // Mapped stops can arrive before GPS. Returning to the overview must
      // never count as fitting the first driver positions.
      const firstFit = saved.key === 'overview' && hasPoints;
      if (!firstFit && saved.size[0] === size[0] && saved.size[1] === size[1]) {
        view.cancelAnimations();
        view.animate({
          center: saved.center,
          resolution: saved.resolution,
          duration: duration(490),
          easing: easeOut,
        });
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
      const { center, resolution, nextCenter, nextResolution } = view.getState();
      const camera =
        nextCenter && nextResolution
          ? { center: nextCenter, resolution: nextResolution }
          : { center, resolution };
      fleetCamera.current = { key: last.current, size, ...camera };
    }
    const selected = stop?.position;
    const single = !!selected && valid(selected);
    focus(scene, single ? [selected] : fitted, single, last.current !== undefined);
    last.current = hasPoints ? key : 'overview';
  }, [drivers.length, driver, stop, stops, fitted, loading]);

  function zoom(by: number) {
    zoomByDelta(map.current!.getView(), by, undefined, duration(260));
  }
  return (
    <section className="lr-map" aria-label="Route map">
      <div className="lr-map-target" ref={target} tabIndex={0} aria-label="Map" />
      {createPortal(
        dots.map((dot) => (
          <div className="lr-marker" key={dot.key} style={{ zIndex: dot.priority }}>
            {dot.content}
          </div>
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
          onClick={() => focus(map.current!, fitted, false, true)}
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
}
