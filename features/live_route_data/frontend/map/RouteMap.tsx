import { useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import { ArrowLeft, Minus, Plus, Scan } from 'lucide-react';
import Map from 'ol/Map.js';
import View from 'ol/View.js';
import { defaults } from 'ol/interaction/defaults.js';
import { easeOut } from 'ol/easing.js';
import type { LiveDriver, LivePoint, LiveStop } from '../../api/index.js';
import { initials, pace, paceLabel, stopState, valid } from '../model.js';
import { duration, focus, project } from './camera.js';
import { streets, sampleExtent } from './tiles.js';

type Marker = { key: string; position: LivePoint; content: ReactNode; priority: number };
type Props = {
  fixture: boolean;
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
          {(hover || active) && <span className="lr-tip">{title}</span>}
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
  const { fixture, driver, stop, chooseDriver, legend, stops } = props;
  const target = useRef<HTMLDivElement>(null);
  const map = useRef<Map | null>(null);
  const [overlay] = useState(() => document.createElement('div'));
  const [failed, setFailed] = useState(false);
  const [retry, setRetry] = useState(0);
  const last = useRef<string>(undefined);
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
    const cancel = () => scene.getView().cancelAnimations();
    scene.getViewport().addEventListener('pointerdown', cancel);
    scene.renderSync();
    return () => {
      scene.getViewport().removeEventListener('pointerdown', cancel);
      overlay.remove();
      scene.dispose();
      map.current = null;
      last.current = undefined;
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
        node.dataset.below = String(y < 94);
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
    const key = JSON.stringify([driver?.id, stop?.id, !!stops.length]);
    if (last.current === key || !fitted.some(valid)) return;
    const selected = stop?.position;
    const single = !!selected && valid(selected);
    focus(map.current!, single ? [selected] : fitted, single, last.current !== undefined);
    last.current = key;
  }, [driver, stop, stops, fitted]);

  function zoom(by: number) {
    const view = map.current!.getView();
    view.cancelAnimations();
    view.animate({ zoom: (view.getZoom() ?? 0) + by, duration: duration(260), easing: easeOut });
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
