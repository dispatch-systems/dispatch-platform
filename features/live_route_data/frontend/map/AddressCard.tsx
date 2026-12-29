import {
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
  type RefObject,
} from 'react';
import { Check, Copy, X } from 'lucide-react';
import type { Map as Scene, MapMouseEvent, VectorSourceSpecification } from 'maplibre-gl';
import type { MapOverlay } from '../../api/index.js';
import { toClipboard } from '../../../../core/shell/frontend/runtime/clipboard.js';
import { lookupBatch } from '../../api/client.js';
import type { Place } from './nearby.js';

type Selection = {
  x: number;
  y: number;
  place?: Place;
  status?: string;
};

export function AddressCard({
  map,
  source,
  version,
  addition,
}: {
  map: RefObject<Scene | null>;
  source: RefObject<VectorSourceSpecification | null>;
  version: string;
  addition: MapOverlay | null;
}) {
  const reports = useRef<ReturnType<typeof lookupBatch>>(undefined);
  const [selection, setSelection] = useState<Selection>();
  const card = useRef<HTMLDivElement>(null);
  const marker = useRef<HTMLSpanElement>(null);
  const nearby = selection?.place?.nearby;
  useLayoutEffect(() => {
    const scene = map.current;
    const pin = marker.current;
    const panel = card.current;
    if (!scene || !nearby || !pin || !panel) return;
    const canvas = scene.getContainer();
    const bottom = panel.offsetWidth === canvas.clientWidth ? panel.offsetTop : canvas.clientHeight;
    const projected = scene.project(nearby);
    const overflow = (value: number, limit: number) =>
      value - Math.max(16, Math.min(value, limit - 16));
    const dx = overflow(projected.x, canvas.clientWidth);
    const dy = overflow(projected.y, bottom);
    // Keep the marker at its true location, including under the mobile bar.
    if (dx || dy) scene.panBy([dx, dy], { animate: false }, { revealAddress: true });
    const point = scene.project(nearby);
    pin.style.left = point.x + 'px';
    pin.style.top = point.y + 'px';
  }, [map, nearby, selection?.status]);
  const pending = useRef<AbortController | null>(null);
  function dismiss() {
    pending.current?.abort();
    pending.current = null;
    setSelection(undefined);
  }
  useEffect(() => {
    const scene = map.current;
    if (!scene) return;
    const canvas = scene.getCanvasContainer();
    const batch = lookupBatch();
    reports.current = batch;
    let held = false;
    let lastHold = -Infinity;
    const release = (event: TouchEvent) => {
      if (!held) return;
      held = false;
      lastHold = performance.now();
      event.preventDefault();
    };
    const reset = () => {
      held = false;
    };
    const cancel = () => {
      if (held) dismiss();
      held = false;
    };
    const double = (event: MapMouseEvent) => {
      if (performance.now() - lastHold < 550) event.preventDefault();
    };
    const outside = (event: MouseEvent) => {
      // Let controls receive their click before the bottom bar moves them.
      if (event.type === 'pointerdown' && !canvas.contains(event.target as Node)) return;
      if (pending.current && !card.current?.contains(event.target as Node)) dismiss();
    };
    const escape = (event: KeyboardEvent) => {
      if (event.key === 'Escape' && pending.current) {
        event.stopPropagation();
        dismiss();
      }
    };
    const select = (event: MapMouseEvent) => {
      event.preventDefault();
      dismiss();
      const template = source.current?.tiles?.[0];
      if (!template || !scene.getLayer('building')) return;
      held = true;
      const { x, y } = event.point;
      const position = { x: x + 322 <= canvas.clientWidth ? x + 12 : x - 322, y: y - 38 };
      const controller = new AbortController();
      pending.current = controller;
      const layers = ['building'];
      if (scene.getLayer('missing-buildings')) layers.push('missing-buildings');
      const rendered = scene.queryRenderedFeatures(event.point, { layers }).length > 0;
      // Fast selections render once, without flashing a loading card.
      const busy = setTimeout(() => {
        if (!controller.signal.aborted) setSelection({ ...position, status: 'Looking up…' });
      }, 120);
      const signal = AbortSignal.any([controller.signal, AbortSignal.timeout(8000)]);
      const started = performance.now();
      void import('./lookup.js')
        .then(({ lookup }) =>
          lookup(template, version, event.lngLat.lng, event.lngLat.lat, signal, addition, rendered),
        )
        .then((place) => {
          if (controller.signal.aborted) return;
          signal.throwIfAborted();
          batch.add(
            !place ? 'missing' : place.nearby ? 'nearby' : 'direct',
            performance.now() - started,
          );
          const pin = place?.nearby ? scene.project(place.nearby) : undefined;
          if (pin && pin.x > x && x >= 322) position.x = x - 322;
          if (pin && pin.x > position.x && pin.x < position.x + 310)
            position.y = y > 162 ? Math.min(y, pin.y) - 154 : Math.max(y, pin.y) + 14;
          setSelection({ ...position, place, status: place ? undefined : 'No address' });
        })
        .catch(() => {
          if (!controller.signal.aborted) batch.add('failed', performance.now() - started);
          if (!controller.signal.aborted)
            setSelection({ ...position, status: 'Address unavailable' });
        })
        .finally(() => clearTimeout(busy));
    };
    const moving = (event: object) => {
      if (!('revealAddress' in event)) dismiss();
    };
    scene.on('contextmenu', select);
    scene.on('movestart', moving);
    scene.on('resize', dismiss);
    scene.on('dblclick', double);
    canvas.addEventListener('pointerdown', reset, true);
    canvas.addEventListener('touchend', release, { capture: true, passive: false });
    canvas.addEventListener('touchcancel', cancel, true);
    document.addEventListener('pointerdown', outside, true);
    document.addEventListener('click', outside, true);
    document.addEventListener('keydown', escape, true);
    return () => {
      pending.current?.abort();
      reports.current = undefined;
      batch.cancel();
      scene.off('contextmenu', select);
      scene.off('movestart', moving);
      scene.off('resize', dismiss);
      scene.off('dblclick', double);
      canvas.removeEventListener('pointerdown', reset, true);
      canvas.removeEventListener('touchend', release, true);
      canvas.removeEventListener('touchcancel', cancel, true);
      document.removeEventListener('pointerdown', outside, true);
      document.removeEventListener('click', outside, true);
      document.removeEventListener('keydown', escape, true);
    };
  }, [map, source, version, addition]);
  if (!selection) return null;
  const current = selection;
  const { place, status, x, y } = current;
  async function copy() {
    const request = pending.current;
    if (!place || !request) return;
    try {
      await toClipboard(place.street + ', ' + place.locality);
      if (!request.signal.aborted) {
        reports.current?.add('copy', 0);
        setSelection({ ...current, status: 'Copied' });
      }
    } catch {
      const text = card.current?.querySelector('.lr-address-text');
      if (text && !request.signal.aborted) {
        window.getSelection()?.selectAllChildren(text);
        setSelection({ ...current, status: 'Select to copy' });
      }
    }
  }
  return (
    <>
      {nearby && <span aria-hidden="true" className="lr-address-pin" ref={marker} />}
      <div
        className="lr-address"
        ref={card}
        role="group"
        aria-label="Map address"
        style={
          {
            '--address-left': x + 'px',
            '--address-top': y + 'px',
          } as CSSProperties
        }
      >
        {place ? (
          <>
            <div className="lr-address-lines">
              {place.nearby && (
                <div className="lr-address-nearby">Nearby · {place.nearby.feet || '<1'} ft</div>
              )}
              <div className="lr-address-text">
                <strong>{place.street}</strong>
                <span>, </span>
                {place.locality}
              </div>
            </div>
            <button
              className="lr-address-copy"
              type="button"
              onClick={() => void copy()}
              aria-live="polite"
            >
              {status === 'Copied' ? <Check size={15} /> : <Copy size={15} />}
              {status ?? 'Copy address'}
            </button>
          </>
        ) : (
          <div role="status">{status}</div>
        )}
        <button
          type="button"
          aria-label="Close address"
          className="lr-address-close"
          onClick={dismiss}
        >
          <X size={16} />
        </button>
      </div>
    </>
  );
}
