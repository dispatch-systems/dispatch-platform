import { useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { ChevronsLeftRight, Maximize, Minus, Plus } from 'lucide-react';
import {
  Map as MapLibreMap,
  addProtocol,
  type StyleSpecification,
  type VectorSourceSpecification,
} from 'maplibre-gl';
import { previewStreet } from '../../api/client.js';
import { duration } from '../map/camera.js';
import { streetStyle } from '../map/style.js';
import { tileSource, transformTileRequest } from '../map/tiles.js';
import { country, frame, lngLat, viewport, type Frame, type XY } from './frame.js';
import { paint, type Hit } from './paint.js';
import { states, date } from './model.js';

export type Basemap = 'live' | 'sample' | 'outline';
addProtocol('survey-streets', async ({ url }, controller) => {
  const match = /^survey-streets:\/\/(\d+)\/(\d+)\/(\d+)$/.exec(url);
  if (!match) return { data: new ArrayBuffer(0) };
  return { data: await previewStreet(match[1]!, match[2]!, match[3]!, controller.signal) };
});

export type Destination = { code: string } | { center: XY; zoom: number; instant?: boolean };
type Props = {
  basemap: Basemap;
  loading: boolean;
  failed: boolean;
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
const smooth = (t: number) => t * t * (3 - 2 * t);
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
  const distance = Math.abs(target.zoom - scene.getZoom());
  const ms = duration(Math.min(1050, 380 + distance * 77));
  if (!animate || ('instant' in goal && goal.instant) || !ms) {
    scene.jumpTo(target);
    return;
  }
  const point = scene.project(target.center);
  // Let long searches travel above the street grid. Nearby selections and
  // single-level steps stay on the same scale with no zoom-out detour.
  if (Math.hypot(point.x - w / 2, point.y - h / 2) > 2 * Math.max(w, h))
    scene.flyTo({ ...target, duration: Math.max(ms, 850), easing: smooth });
  else scene.easeTo({ ...target, duration: ms, easing: smooth });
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
  const base = streetStyle(dark ? 'dark' : 'light', source);
  // Only streets. Survey numbers must be from the selected publication.
  base.sources = { streets: source };
  base.layers = base.layers.filter(
    (l) =>
      l.id === 'background' ||
      ('source' in l &&
        l.source === 'streets' &&
        l.id !== 'housenumber' &&
        l.id !== 'place-country'),
  );
  // Keep local city names through the handoff to street labels. The
  // fleet's regional rank cutoff hides smaller cities even at city scale.
  for (const layer of base.layers) {
    if (layer.type === 'background') continue;
    layer.minzoom = Math.max(4.7, layer.minzoom ?? 0);
    if (layer.id === 'street-label') layer.minzoom = 10;
    if (layer.id === 'place-city' && layer.type === 'symbol') {
      layer.maxzoom = 13;
      layer.filter = [
        'all',
        ['in', ['get', 'class'], ['literal', ['city', 'town']]],
        [
          '<=',
          ['coalesce', ['to-number', ['get', 'rank']], 99],
          ['step', ['zoom'], 5, 5.7, 10, 8.5, 16, 10.5, 99],
        ],
      ];
    }
  }
  return base;
}
export function Viewport({
  basemap,
  failed,
  loading,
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
  const zoomGoal = useRef<number | undefined>(undefined);
  const [cut, wipe] = useState(50);
  const [failure, fail] = useState('');
  const [preparing, setPreparing] = useState(true);
  const [retry, again] = useState(0);
  const draw = useRef<(p?: XY) => Hit | undefined>(() => undefined);
  const props = { choose, data, cut, destination, onGesture, loading, failed };
  const latest = useRef(props);
  latest.current = props;
  const last = useRef<Destination | undefined>(undefined);
  useLayoutEffect(() => {
    const container = target.current!;
    const surface = canvas.current!;
    const ctx = surface.getContext('2d')!;
    const dark = () => document.documentElement.dataset.theme === 'dark';
    let scene: MapLibreMap;
    let source: VectorSourceSpecification | undefined =
      basemap === 'sample'
        ? { type: 'vector', tiles: ['survey-streets://{z}/{x}/{y}'], minzoom: 4, maxzoom: 14 }
        : undefined;
    fail('');
    setPreparing(true);
    try {
      scene = new MapLibreMap({
        container,
        style: style(dark(), source),
        attributionControl: false,
        dragRotate: false,
        pitchWithRotate: false,
        touchPitch: false,
        renderWorldCopies: false,
        minZoom: 1,
        maxZoom: 20,
        fadeDuration: duration(180),
        transformRequest: transformTileRequest,
      });
    } catch {
      fail('Map unavailable');
      return;
    }
    scene.touchZoomRotate.disableRotation();
    map.current = scene;
    const controller = new AbortController();
    let band: Props['data']['layer'] | undefined;
    const sync = () => {
      const v = view(scene);
      if (v.width && v.height) {
        band = viewport(v).layer;
        position(v);
      }
    };
    let night = dark();
    // Blend only adjacent scales from the same comparison. During a pan
    // keep the last good window under the moving camera until its replacement
    // arrives. A date change, metric change or error clears it immediately.
    let shown: Props['data'] | undefined;
    let outgoing: Props['data'] | undefined;
    let started = 0;
    let dirty = false;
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
      const { data, cut, loading, failed } = latest.current;
      const time = performance.now();
      if (
        failed ||
        shown?.index !== data.index ||
        shown.metric !== data.metric ||
        shown.split !== data.split
      ) {
        shown = undefined;
        outgoing = undefined;
      }
      if (!loading || !shown) {
        if (shown && data.layer !== shown.layer) {
          outgoing = shown;
          started = time;
        }
        shown = data;
      }
      const fade = outgoing ? duration(190) : 0;
      const t = fade ? Math.min(1, (time - started) / fade) : 1;
      const mix = smooth(t);
      ctx.resetTransform();
      ctx.clearRect(0, 0, w, h);
      if (outgoing && mix < 1) {
        paint(ctx, v, { ...outgoing, cut, dark: night }, undefined, 1 - mix);
        dirty = true;
        scene.triggerRepaint();
      } else outgoing = undefined;
      return paint(
        ctx,
        v,
        { ...shown, cut, dark: night },
        loading || failed ? undefined : pointer,
        mix,
      );
    };
    const update = () => {
      draw.current();
    };
    scene.on('movestart', (e) => {
      if (e.originalEvent) latest.current.onGesture();
    });
    // Paint in the same frame as the WebGL basemap, even on a trackpad
    // that emits several move events in one frame. Only the cheap overview
    // changes mid-flight. The bounded detail window waits for moveend.
    scene.on('move', () => {
      dirty = true;
      const zoom = scene.getZoom();
      if ((zoom < 5.4 && band !== 'states') || (zoom >= 5.4 && zoom < 10.5 && band !== 'regions'))
        sync();
    });
    scene.on('render', () => {
      if (!dirty) return;
      dirty = false;
      update();
    });
    scene.on('moveend', () => {
      zoomGoal.current = undefined;
      sync();
    });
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
      if (basemap !== 'live' || requested || scene.getZoom() < 4.7) return;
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
    scene.on('idle', () => {
      if (!requested || source) setPreparing(false);
    });
    scene.on('error', (e: { sourceId?: string; error?: unknown }) => {
      if (e.sourceId === 'streets' && e.error && !controller.signal.aborted)
        fail('Streets unavailable');
    });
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
      zoomGoal.current = undefined;
      map.current = null;
      scene.remove();
    };
  }, [basemap, position, retry]);
  useLayoutEffect(() => {
    if (map.current && last.current !== destination) {
      last.current = destination;
      move(map.current, destination, true);
    }
  }, [destination]);
  useLayoutEffect(() => {
    draw.current();
  }, [data, cut]);
  function step(by: number) {
    const scene = map.current;
    if (!scene) return;
    onGesture();
    // Continue a burst of taps to the requested level without stopping to
    // fetch intermediate windows on each click.
    const goal = (zoomGoal.current ?? scene.getZoom()) + by;
    zoomGoal.current = Math.min(scene.getMaxZoom(), Math.max(scene.getMinZoom(), goal));
    scene.zoomTo(zoomGoal.current, { duration: duration(250), easeId: 'coverage-zoom' });
  }
  return (
    <div className="md-map" aria-busy={!failure && (preparing || loading)}>
      <div
        className="md-surface"
        ref={target}
        aria-label="Coverage map"
        data-layer={data.layer}
        data-zoom={Math.floor(zoom)}
      />
      <canvas
        ref={canvas}
        className="md-overlay"
        aria-hidden="true"
        hidden={preparing && !failure && zoom >= 5.4 && basemap !== 'outline'}
      />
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
        <button aria-label="Zoom in" onClick={() => step(1)}>
          <Plus size={17} />
        </button>
        <button aria-label="Reset map" onClick={reset}>
          <Maximize size={16} />
        </button>
        <button aria-label="Zoom out" onClick={() => step(-1)}>
          <Minus size={17} />
        </button>
      </div>
      {preparing && !failure && !loading && !failed && zoom >= 5.4 && (
        <span className="md-notice md-loading" role="status">
          Loading map…
        </span>
      )}
      {failure && (
        <button className="md-notice" onClick={() => again((n) => n + 1)}>
          {failure} · Retry
        </button>
      )}
      {children}
    </div>
  );
}
