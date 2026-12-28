import { useEffect, useState } from 'react';
import { Play, Pause } from 'lucide-react';
import { count, date, percent, signed, type Period } from './model.js';
import { Segments } from './common.js';

export function Progress({
  period,
  open,
  history = false,
}: {
  period: Period;
  open: () => void;
  history?: boolean;
}) {
  const { days, code, start, end, select } = period;
  const [mode, choose] = useState('Copyable');
  const [playing, play] = useState(false);
  const bars = mode === 'Gains & losses';
  const key = mode === 'Numbered' ? 'number' : 'copy';
  const first = Math.max(0, Math.min(end - 7, days.length - 14));
  const points = days.slice(first, first + 14).map((d, i) => {
    const s = count(d, code),
      index = i + first;
    return { ...s, index, date: date(d.day), value: s.n ? (s[key] * 100) / s.n : 0 };
  });
  const values = points.filter((p) => p.n).map((p) => p.value);
  const low = Math.max(0, Math.floor(Math.min(100, ...values)) - 1),
    high = Math.max(low + 1, Math.min(100, Math.ceil(Math.max(0, ...values)) + 1));
  const max = Math.max(1, ...points.flatMap((p) => [p.gained, p.lost]));
  const x = (i: number) => (1000 * (i + 0.5)) / points.length;
  const y = (n: number) => 108 - ((n - low) * 96) / (high - low);
  const a = count(days[start]!, code),
    b = count(days[end]!, code);
  useEffect(() => {
    if (!playing) return;
    const next = window.setTimeout(() => {
      if (end >= days.length - 1) play(false);
      else select(end, end + 1);
    }, 950);
    return () => window.clearTimeout(next);
  }, [playing, end, days.length, select]);
  return (
    <section className="md-panel md-progress">
      <div className="md-line">
        <h2>Daily progress</h2>
        <Segments
          options={['Copyable', 'Numbered', 'Gains & losses']}
          value={mode}
          choose={choose}
          label="Trend"
        />
        <button
          className="md-action"
          disabled={days.length < 2}
          onClick={() => {
            if (!playing && end === days.length - 1) select(0, 1);
            play(!playing);
          }}
        >
          {playing ? <Pause size={14} /> : <Play size={14} />}
          {playing ? 'Pause' : 'Play'}
        </button>
      </div>
      <div className="md-plot">
        <div className="md-axis">
          {(bars
            ? [signed(max), '0', signed(-max)]
            : [high + '%', (high + low) / 2 + '%', low + '%']
          ).map((value, i) => (
            <span key={i}>{value}</span>
          ))}
        </div>
        <svg viewBox="0 0 1000 120" preserveAspectRatio="none" aria-hidden="true">
          {[12, 60, 108].map((pos) => (
            <path key={pos} d={'M0 ' + pos + 'h1000'} stroke="var(--border)" />
          ))}
          {!bars && (
            <path
              d={points
                .map((p, i) =>
                  p.n ? (points[i - 1]?.n ? 'L' : 'M') + x(i) + ' ' + y(p.value) : '',
                )
                .join(' ')}
              fill="none"
              stroke="var(--primary)"
              strokeWidth={2.5}
              vectorEffect="non-scaling-stroke"
            />
          )}
          {points.map((p, i) =>
            bars ? (
              <g key={i}>
                <rect
                  x={x(i) - 14}
                  y={60 - (47 * p.gained) / max}
                  width="28"
                  height={(47 * p.gained) / max}
                  fill="#13a177"
                  rx="3"
                />
                <rect
                  x={x(i) - 14}
                  y={60}
                  width="28"
                  height={(47 * p.lost) / max}
                  fill="#de555c"
                  rx="3"
                />
              </g>
            ) : p.n ? (
              <g key={i}>
                {[start, end].includes(p.index) && (
                  <path d={'M' + x(i) + ' 0v120'} stroke="var(--primary)" strokeDasharray="4 4" />
                )}
                <circle
                  cx={x(i)}
                  cy={y(p.value)}
                  r={p.index === end ? 5 : 3.5}
                  fill={p.index === start ? 'var(--card)' : 'var(--primary)'}
                  stroke="var(--primary)"
                  strokeWidth={2}
                />
              </g>
            ) : null,
          )}
        </svg>
        <div className="md-hits">
          {points.map((p) => {
            const label =
              p.date +
              ' · ' +
              (bars ? signed(p.gained) + ' / ' + signed(-p.lost) : percent(p[key], p.n));
            return (
              <button
                key={p.index}
                title={label}
                aria-label={label}
                aria-pressed={p.index === end || p.index === start}
                onClick={() => {
                  play(false);
                  select(Math.max(0, p.index - 1), p.index);
                }}
              >
                <span>{p.date}</span>
              </button>
            );
          })}
        </div>
      </div>
      <div className="md-line">
        <span>
          {date(days[start]!.day)} – {date(days[end]!.day)}
          <strong>
            {percent(a[key], a.n)} → {percent(b[key], b.n)}
          </strong>
        </span>
        <button className="md-link" onClick={open}>
          {history ? 'View on map' : 'Daily history'}
        </button>
      </div>
    </section>
  );
}
