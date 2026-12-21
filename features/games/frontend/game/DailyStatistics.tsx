import type { GameStanding } from '../../api/generated/GameStanding.js';
import './statistics.css';

function Counts({ rows, className }: { rows: [string, number | string][]; className: string }) {
  return (
    <dl className={className}>
      {rows.map(([label, value]) => (
        <div key={label}>
          <dt>{label}</dt>
          <dd>{value}</dd>
        </div>
      ))}
    </dl>
  );
}

export function DailyStatistics({
  mine,
  solved,
  label,
  rows,
}: {
  mine: GameStanding;
  solved: number;
  label: string;
  rows: [string, number | string][];
}) {
  return (
    <div>
      <Counts
        className="daily-counts"
        rows={[
          ['Streak', mine.streak],
          ['Best streak', mine.bestStreak],
          ['Played', mine.played],
          ['Points', mine.points],
        ]}
      />
      <Counts
        className="daily-stats"
        rows={[
          [label, solved],
          ['Success rate', mine.played ? Math.round((100 * solved) / mine.played) + '%' : '—'],
          ...rows,
        ]}
      />
    </div>
  );
}
