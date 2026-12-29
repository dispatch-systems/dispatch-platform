import { useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { ChevronsLeftRight, Maximize, Minus, Plus } from 'lucide-react';
import {
  Map as MapLibreMap,
  type StyleSpecification,
  type VectorSourceSpecification,
} from 'maplibre-gl';
import { streetStyle } from '../map/style.js';
import { tileSource, transformTileRequest } from '../map/tiles.js';
import { country, frame, lngLat, type Frame, type XY } from './frame.js';
import { paint, type Hit } from './paint.js';
import { states, date } from './model.js';

export type Destination = { code: string } | { center: XY; zoom: number; instant?: boolean };
type Props = {
  local: boolean;
  destination: Destination;
  position: (v: Frame) => void;
  data: Omit<Parameters<typeof paint>[2], 'cut' | 'dark'>;
  choose: (hit?: Hit) => void;
  reset: () => void;
  onGesture: () => void;
  zoom: number;
  before: string;
  after: string;
  children?: ReactNode;
};
function view(scene: MapLibreMap) {
  const { lng, lat } = scene.getCenter();
  const box = scene.getContainer();
  return frame(lng, lat, scene.getZoom(), box.clientWidth, box.clientHeight);
}
function move(scene: MapLibreMap, goal: Destination, animate: boolean) {
  const { clientWidth: w, clientHeight: h } = scene.getContainer();
  if (!w || !h) return;
  let target;
  if ('code' in goal) {
    const [l, t, r, b] = states[goal.code]?.[3] ?? country;
    const scale = Math.min(Math.max(80, w - 40) / (r - l), Math.max(100, h - 50) / (b - t));
    target = {
      center: lngLat((l + r) / 2, (t + b) / 2),
      zoom: Math.min(12, 14 + Math.log2(scale / 512)),
    };
  } else target = { center: lngLat(...goal.center), zoom: goal.zoom };
  scene.easeTo({ ...target, duration: animate && !('instant' in goal && goal.instant) ? 310 : 0 });
}
function style(dark: boolean, source?: VectorSourceSpecification): StyleSpecification {
  if (!source)
    return {
      version: 8,
      sources: {},
      layers: [
        {
          id: 'background',
          type: 'background',
          paint: { 'background-color': dark ? '#1a283a' : '#f1f5f9' },
        },
      ],
    };
  const base = streetStyle(dark, source);
  // Only streets. Survey numbers must be from the selected publication.
  base.sources = { streets: source };
  base.layers = base.layers.filter(
    (l) =>
      l.id === 'background' || ('source' in l && l.source === 'streets' && l.id !== 'housenumber'),
  );
  return base;
}
export function Viewport({
  local,
  destination,
  position,
  data,
  choose,
  reset,
  onGesture,
  zoom,
  before,
  after,
  children,
}: Props) {
  const target = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const map = useRef<MapLibreMap | null>(null);
  const [cut, wipe] = useState(50);
  const [failure, fail] = useState('');
  const [retry, again] = useState(0);
  const draw = useRef<(p?: XY) => Hit | undefined>(() => undefined);
  const latest = useRef({ choose, data, cut, destination, onGesture });
  latest.current = { choose, data, cut, destination, onGesture };
  const last = useRef<Destination | undefined>(undefined);
  useLayoutEffect(() => {
    const container = target.current!;
    const surface = canvas.current!;
    const ctx = surface.getContext('2d')!;
    const dark = () => document.documentElement.dataset.theme === 'dark';
    let scene: MapLibreMap;
    fail('');
    try {
      scene = new MapLibreMap({
        container,
        style: style(dark()),
        attributionControl: false,
        dragRotate: false,
        pitchWithRotate: false,
        touchPitch: false,
        renderWorldCopies: false,
        minZoom: 1,
        maxZoom: 20,
        fadeDuration: 100,
        transformRequest: transformTileRequest,
      });
    } catch {
      fail('Map unavailable');
      return;
    }
    scene.touchZoomRotate.disableRotation();
    map.current = scene;
    const controller = new AbortController();
    let source: VectorSourceSpecification | undefined;
    const sync = () => {
      const v = view(scene);
      if (v.width && v.height) position(v);
    };
    let night = dark();
    draw.current = (pointer) => {
      const v = view(scene);
      if (!v.width || !v.height) return;
      const ratio = Math.min(2, window.devicePixelRatio);
      const w = Math.round(v.width * ratio),
        h = Math.round(v.height * ratio);
      if (w !== surface.width || h !== surface.height) {
        surface.width = w;
        surface.height = h;
      }
      const { data, cut } = latest.current;
      return paint(ctx, v, { ...data, cut, dark: night }, pointer);
    };
    const update = () => {
      draw.current();
    };
    scene.on('movestart', (e) => {
      if (e.originalEvent) latest.current.onGesture();
    });
    scene.on('move', update);
    scene.on('moveend', sync);
    scene.on('click', ({ point }) => latest.current.choose(draw.current([point.x, point.y])));
    const theme = () => {
      night = dark();
      scene.setStyle(style(night, source));
      update();
    };
    const observer = new MutationObserver(theme);
    observer.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ['data-theme'],
    });
    // The country overview is drawn entirely from daily totals and local
    // boundaries. Only a closer camera needs public streets.
    let requested = false;
    const streets = () => {
      if (local || requested || scene.getZoom() < 5.4) return;
      requested = true;
      void tileSource(false, controller.signal)
        .then((s) => {
          if (controller.signal.aborted) return;
          source = s;
          theme();
        })
        .catch(() => {
          if (!controller.signal.aborted) fail('Streets unavailable');
        });
    };
    scene.on('zoom', streets);
    const resize = new ResizeObserver(() => {
      const old = scene.getCanvas().getBoundingClientRect();
      if (old.width === container.clientWidth && old.height === container.clientHeight) return;
      scene.resize();
      sync();
      update();
    });
    resize.observe(container);
    last.current = latest.current.destination;
    move(scene, last.current, false);
    streets();
    sync();
    update();
    return () => {
      controller.abort();
      resize.disconnect();
      observer.disconnect();
      draw.current = () => undefined;
      map.current = null;
      scene.remove();
    };
  }, [local, position, retry]);
  useLayoutEffect(() => {
    if (map.current && last.current !== destination) {
      last.current = destination;
      move(map.current, destination, true);
    }
  }, [destination]);
  useLayoutEffect(() => {
    draw.current();
  }, [data, cut]);
  return (
    <div className="md-map">
      <div
        className="md-surface"
        ref={target}
        aria-label="Coverage map"
        data-layer={data.layer}
        data-zoom={Math.floor(zoom)}
      />
      <canvas ref={canvas} className="md-overlay" aria-hidden="true" />
      {data.split && (
        <>
          <b className="md-start">{date(before)}</b>
          <b className="md-end">{date(after)}</b>
          <div className="md-divider" style={{ left: cut + '%' }}>
            <ChevronsLeftRight size={30} />
          </div>
          <input
            type="range"
            className="md-range"
            min={0}
            max={100}
            aria-label="Compare days"
            value={cut}
            onChange={(e) => wipe(Number(e.target.value))}
          />
        </>
      )}
      <div className="md-zoom">
        <button
          aria-label="Zoom in"
          onClick={() => {
            onGesture();
            map.current?.zoomIn();
          }}
        >
          <Plus size={17} />
        </button>
        <button aria-label="Reset map" onClick={reset}>
          <Maximize size={16} />
        </button>
        <button
          aria-label="Zoom out"
          onClick={() => {
            onGesture();
            map.current?.zoomOut();
          }}
        >
          <Minus size={17} />
        </button>
      </div>
      {failure && (
        <button className="md-notice" onClick={() => again((n) => n + 1)}>
          {failure} · Retry
        </button>
      )}
      {children}
    </div>
  );
}
