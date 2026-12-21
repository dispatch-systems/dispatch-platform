import { Sun, SunDim } from 'lucide-react';
import { useRef, useState, type CSSProperties, type PointerEvent } from 'react';
import { Spectrum } from './Spectrum.js';
import { atPoint, fromHex, hex, marker } from './wheel.js';

type Props = {
  name: string;
  busy: boolean;
  reveal: (value: string) => void;
};

export function Picker({ name, busy, reveal }: Props) {
  const [tint, setTint] = useState({ hue: 8, saturation: 0.62 });
  const [light, setLight] = useState(97);
  const [draft, setDraft] = useState<string>();
  const pointer = useRef<number | null>(null);
  const point = marker(tint);
  const color = '#' + hex(tint, light);

  function move(event: PointerEvent<HTMLDivElement>) {
    if (pointer.current !== event.pointerId || busy) return;
    const box = event.currentTarget.getBoundingClientRect();
    const x = ((event.clientX - box.left) * 2) / box.width - 1;
    const y = ((event.clientY - box.top) * 2) / box.height - 1;
    setTint((previous) => atPoint(x, y, previous.hue));
  }

  function end(event: PointerEvent<HTMLDivElement>) {
    if (pointer.current === event.pointerId) pointer.current = null;
  }

  return (
    <div className="mix">
      <div className="picker">
        <div
          className="wheel"
          role="group"
          aria-label="Color wheel"
          onPointerDown={(event) => {
            if (busy || pointer.current !== null || event.button !== 0) return;
            event.currentTarget.setPointerCapture(event.pointerId);
            pointer.current = event.pointerId;
            move(event);
          }}
          onPointerMove={move}
          onPointerUp={(event) => {
            move(event);
            end(event);
          }}
          onPointerCancel={end}
          onLostPointerCapture={end}
        >
          <Spectrum brightness={light} />
          <div
            className="pin"
            style={{
              left: 50 + 50 * point.x + '%',
              top: 50 + 50 * point.y + '%',
              backgroundColor: color,
            }}
          />
          <input
            type="range"
            className="axis"
            aria-label="Hue"
            min="0"
            max="359.9"
            step="0.1"
            disabled={busy}
            value={(Math.round(tint.hue * 10) % 3600) / 10}
            onChange={(e) => setTint({ ...tint, hue: e.currentTarget.valueAsNumber })}
          />
          <input
            type="range"
            className="axis"
            aria-label="Saturation"
            min="0"
            max="100"
            step="0.1"
            disabled={busy}
            value={Math.round(tint.saturation * 1000) / 10}
            onChange={(e) => setTint({ ...tint, saturation: e.currentTarget.valueAsNumber / 100 })}
          />
        </div>
        <div className="light">
          <SunDim size={18} aria-hidden="true" />
          <input
            aria-label="Brightness"
            type="range"
            min="0"
            max="100"
            step="0.1"
            disabled={busy}
            value={light}
            style={
              {
                '--bright': '#' + hex(tint, 100),
                color,
              } as CSSProperties
            }
            onChange={(event) => setLight(event.currentTarget.valueAsNumber)}
          />
          <Sun size={22} aria-hidden="true" />
        </div>
      </div>
      <div className="ticket">
        <div className="paper">
          <div className="paint" style={{ backgroundColor: color }} />
          <div className="label">
            <h2>{name}</h2>
            <input
              className="hex"
              aria-label="Hex color"
              spellCheck={false}
              autoComplete="off"
              disabled={busy}
              value={draft ?? color}
              onFocus={(event) => event.currentTarget.select()}
              onChange={(event) => {
                const text = event.currentTarget.value;
                setDraft(text);
                const selected = fromHex(text, tint);
                if (selected) {
                  setTint({ hue: selected.hue, saturation: selected.saturation });
                  setLight(selected.brightness);
                }
              }}
              onBlur={() => setDraft(undefined)}
              onKeyDown={(event) => {
                if (event.key === 'Enter' || event.key === 'Escape') event.currentTarget.blur();
              }}
            />
          </div>
        </div>
      </div>
      <button
        className="primary"
        type="button"
        disabled={busy || (draft !== undefined && !fromHex(draft, tint))}
        onClick={() => reveal(color.slice(1))}
      >
        Reveal
      </button>
    </div>
  );
}
