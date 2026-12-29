import { ChevronLeft, ChevronRight, MapPinned } from 'lucide-react';
import type { ReactNode } from 'react';
import { date, type Period } from './model.js';

export function Segments({
  options,
  value,
  choose,
  label,
}: {
  options: string[];
  value: string;
  choose: (v: string) => void;
  label: string;
}) {
  return (
    <div role="group" aria-label={label} className="md-options">
      {options.map((o) => (
        <button key={o} aria-pressed={o === value} onClick={() => choose(o)}>
          {o}
        </button>
      ))}
    </div>
  );
}
export function Metric({
  title,
  value,
  detail,
  icon: Icon = MapPinned,
  color = '',
}: {
  title: string;
  value: ReactNode;
  detail: ReactNode;
  icon?: typeof MapPinned;
  color?: string;
}) {
  return (
    <div className="md-panel md-metric">
      <span>
        <Icon size={16} />
        {title}
      </span>
      <strong className={color}>{value}</strong>
      <small>{detail}</small>
    </div>
  );
}
export function Bar({ value, color }: { value: number; color?: string }) {
  return (
    <div className="md-track">
      <span
        style={{ width: Math.max(0, Math.min(100, 100 * value || 0)) + '%', background: color }}
      />
    </div>
  );
}
export function Rows({ items }: { items: [string, ReactNode][] }) {
  return (
    <dl className="md-rows">
      {items.map(([name, value]) => (
        <div key={name}>
          <dt>{name}</dt>
          <dd>{value}</dd>
        </div>
      ))}
    </dl>
  );
}
export function Dates({ period: { start, end, days, select } }: { period: Period }) {
  const picker = (from: boolean) => (
    <select
      aria-label={from ? 'From date' : 'To date'}
      value={from ? start : end}
      onChange={(e) => {
        const i = Number(e.target.value);
        if (from) select(i, Math.max(end, i));
        else select(Math.min(start, i), i);
      }}
    >
      {days.map((d, i) => (
        <option key={d.day} value={i}>
          {date(d.day)}
          {days[0]!.day.slice(0, 4) !== days.at(-1)!.day.slice(0, 4) ? ' ' + d.day.slice(0, 4) : ''}
        </option>
      ))}
    </select>
  );
  return (
    <div className="md-dates">
      <button
        disabled={!start}
        aria-label="Previous day"
        onClick={() => select(start - 1, end - 1)}
      >
        <ChevronLeft size={16} />
      </button>
      {picker(true)}
      <span>→</span>
      {picker(false)}
      <button
        disabled={end === days.length - 1}
        aria-label="Next day"
        onClick={() => select(start + 1, end + 1)}
      >
        <ChevronRight size={16} />
      </button>
    </div>
  );
}
