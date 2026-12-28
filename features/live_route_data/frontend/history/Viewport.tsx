import { useState, useRef, useLayoutEffect, type ReactNode, type PointerEvent } from 'react';
import { Plus, Minus, Maximize, ChevronsLeftRight } from 'lucide-react';
import { frame, fit, origin, type Frame } from './frame.js';
import { date } from './model.js';

export function Viewport({
  before,
  after,
  draw,
  split,
  initial = origin,
  street = false,
}: {
  before: string;
  after: string;
  draw: (old: boolean, view: Frame, scale: number) => ReactNode;
  split: boolean;
  initial?: Frame;
  street?: boolean;
}) {
  const [view, set] = useState(initial);
  const [cut, wipe] = useState(47);
  const drag = useRef<{ id: number; x: number; y: number; origin: Frame; moving: boolean }>(
    undefined,
  );
  const ignore = useRef(false);
  const surface = useRef<HTMLDivElement>(null);
  const [box, measure] = useState({ width: 1, height: 1 });
  useLayoutEffect(() => {
    const element = surface.current!;
    const observer = new ResizeObserver(([entry]) => {
      if (entry && entry.contentRect.width && entry.contentRect.height) measure(entry.contentRect);
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, []);
  const aspect = street ? 1 : 1080 / 635;
  const height = Math.min(box.height, box.width / aspect);
  const current = fit(view, box.width / (height * aspect), box.height / height);
  const scale = Math.min(160, Math.max(72, (4096 * 12) / height));

  function down(e: PointerEvent<HTMLDivElement>) {
    if (!e.isPrimary || e.button !== 0) return;
    ignore.current = false;
    drag.current = { id: e.pointerId, x: e.clientX, y: e.clientY, origin: current, moving: false };
  }
  function move(e: PointerEvent<HTMLDivElement>) {
    const hit = drag.current;
    if (!hit || hit.id !== e.pointerId || view.zoom === 1) return;
    const dx = e.clientX - hit.x,
      dy = e.clientY - hit.y;
    if (!hit.moving && Math.hypot(dx, dy) < 5) return;
    if (!hit.moving) e.currentTarget.setPointerCapture(hit.id);
    hit.moving = ignore.current = true;
    set(frame(hit.origin, hit.origin.zoom, dx / (height * aspect), dy / height));
  }
  function end(e: PointerEvent<HTMLDivElement>) {
    if (drag.current?.id === e.pointerId) drag.current = undefined;
  }
  return (
    <div className={'md-map' + (street ? ' md-street' : '')}>
      <div
        ref={surface}
        className="md-surface"
        style={{
          touchAction: view.zoom > 1 ? 'none' : 'pan-y',
          cursor: view.zoom > 1 ? 'grab' : 'default',
        }}
        onPointerDown={down}
        onPointerMove={move}
        onPointerUp={end}
        onLostPointerCapture={end}
        onPointerCancel={end}
        onClickCapture={(e) => {
          if (ignore.current && e.detail) e.stopPropagation();
        }}
      >
        {draw(false, current, scale)}
        {split && (
          <div className="md-before" style={{ clipPath: 'inset(0 ' + (100 - cut) + '% 0 0)' }}>
            {draw(true, current, scale)}
          </div>
        )}
      </div>
      {split && (
        <>
          <b className="md-start">{date(before)}</b>
          <b className="md-end">{date(after)}</b>
          <div className="md-divider" style={{ left: cut + '%' }}>
            <ChevronsLeftRight size={29} />
          </div>
          <input
            className="md-range"
            type="range"
            min={2}
            max={98}
            value={cut}
            aria-label="Compare days"
            onChange={(e) => wipe(Number(e.target.value))}
          />
        </>
      )}
      <div className="md-zoom">
        <button
          aria-label="Zoom in"
          disabled={view.zoom === 16}
          onClick={() => set(frame(current, view.zoom * 1.6))}
        >
          <Plus size={17} />
        </button>
        <button aria-label="Reset map" onClick={() => set(origin)}>
          <Maximize size={16} />
        </button>
        <button
          aria-label="Zoom out"
          disabled={view.zoom === 1}
          onClick={() => set(frame(current, view.zoom / 1.6))}
        >
          <Minus size={17} />
        </button>
      </div>
    </div>
  );
}
