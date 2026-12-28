import { useEffect, useRef, useState, type CSSProperties, type RefObject } from 'react';
import { Check, Copy, X } from 'lucide-react';
import type { Map as Scene, MapMouseEvent, VectorSourceSpecification } from 'maplibre-gl';
import type { MapOverlay } from '../../api/index.js';
import { toClipboard } from '../../../../core/shell/frontend/runtime/clipboard.js';

type Place = { street: string; locality: string };
type Selection = { x: number; y: number; place?: Place; status?: string };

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
  const [selection, setSelection] = useState<Selection>();
  const card = useRef<HTMLDivElement>(null);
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
      if (!template || scene.getZoom() < 17.3 || !scene.getLayer('building')) return;
      held = true;
      const { x, y } = event.point;
      const position = { x: x + 322 <= canvas.clientWidth ? x + 12 : x - 322, y: y - 38 };
      const controller = new AbortController();
      pending.current = controller;
      if (!scene.queryRenderedFeatures(event.point, { layers: ['building'] }).length) {
        setSelection({ ...position, status: 'No address' });
        return;
      }
      setSelection({ ...position, status: 'Looking up…' });
      const signal = AbortSignal.any([controller.signal, AbortSignal.timeout(8000)]);
      void import('./lookup.js')
        .then(({ lookup }) =>
          lookup(template, version, event.lngLat.lng, event.lngLat.lat, signal, addition),
        )
        .then((place) => {
          if (!controller.signal.aborted)
            setSelection({ ...position, place, status: place ? undefined : 'No address' });
        })
        .catch(() => {
          if (!controller.signal.aborted)
            setSelection({ ...position, status: 'Address unavailable' });
        });
    };
    scene.on('contextmenu', select);
    scene.on('movestart', dismiss);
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
      scene.off('contextmenu', select);
      scene.off('movestart', dismiss);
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
  const { place, status, x, y } = selection;
  async function copy() {
    const request = pending.current;
    if (!place || !request) return;
    try {
      await toClipboard(place.street + ', ' + place.locality);
      if (!request.signal.aborted) setSelection({ x, y, place, status: 'Copied' });
    } catch {
      const text = card.current?.querySelector('.lr-address-text');
      if (text && !request.signal.aborted) {
        window.getSelection()?.selectAllChildren(text);
        setSelection({ x, y, place, status: 'Select to copy' });
      }
    }
  }
  return (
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
          <div className="lr-address-text">
            <strong>{place.street}</strong>
            <span>, </span>
            {place.locality}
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
  );
}
