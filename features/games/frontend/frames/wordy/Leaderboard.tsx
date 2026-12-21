import { Flame } from 'lucide-react';
import { useState } from 'react';
import { DataState } from '../../../../../core/shell/frontend/ui/index.js';
import { useWordyLeaderboard } from '../../../api/client.js';
import type { WordyStanding } from '../../../api/generated/WordyStanding.js';
import { useRollover } from './rollover.js';
import './leaderboard.css';

const periods = [
  ['today', 'Today'],
  ['month', 'This month'],
  ['all', 'All time'],
] as const;
const scopes = [
  ['dsp', 'My DSP'],
  ['all', 'All DSPs'],
] as const;
const standing = [
  ['streak', 'Streak'],
  ['bestStreak', 'Best streak'],
  ['played', 'Played'],
  ['points', 'All-time pts'],
] as const satisfies readonly (readonly [keyof WordyStanding, string])[];

/** One of the leaderboard's choices: a group of buttons, the one in use pressed. */
function Choice<T extends string>({
  label,
  value,
  options,
  onChange,
}: {
  label: string;
  value: T;
  options: readonly (readonly [T, string])[];
  onChange: (value: T) => void;
}) {
  return (
    <div className="wordy-choice" role="group" aria-label={label}>
      {options.map(([id, text]) => (
        <button key={id} type="button" aria-pressed={value === id} onClick={() => onChange(id)}>
          {text}
        </button>
      ))}
    </div>
  );
}

/**
 * Wordy's leaderboard, as the Games page shows it: the member's standing, then the players. It
 * is drawn whole from the first, so nothing moves as its numbers and players arrive.
 */
export function Leaderboard({ revision }: { revision: number }) {
  const [period, setPeriod] = useState<(typeof periods)[number][0]>('today');
  const [scope, setScope] = useState<(typeof scopes)[number][0]>('dsp');
  const { data, stale, error, refresh } = useWordyLeaderboard(period, scope, revision);
  useRollover(refresh);
  // Their own standing is the same whatever is chosen.
  const mine = (data ?? stale)?.mine;
  return (
    <div className="wordy-leaderboard">
      <dl>
        {standing.map(([key, label]) => (
          <div key={key}>
            <dt>{label}</dt>
            <dd>{mine?.[key]}</dd>
          </div>
        ))}
      </dl>
      <div className="wordy-choices">
        <Choice label="Period" value={period} options={periods} onChange={setPeriod} />
        <Choice label="Players" value={scope} options={scopes} onChange={setScope} />
      </div>
      <div className="wordy-players">
        <DataState data={data} error={error} retry={refresh}>
          {({ rows }) =>
            rows.length ? (
              <ol>
                {rows.map((row, place) => (
                  // A row names no one but by what it shows, so its place is all that tells it apart.
                  <li key={place} data-you={row.you} data-rank={row.rank}>
                    <span className="wordy-rank">{row.rank}</span>
                    <span className="wordy-player">
                      <b>{row.name}</b>
                      {row.dsp && <small>{row.dsp}</small>}
                      {row.you && <em>You</em>}
                    </span>
                    {row.streak > 0 && (
                      <span className="wordy-streak">
                        <Flame size={14} aria-hidden="true" />
                        {row.streak}
                        <span> day streak</span>
                      </span>
                    )}
                    <span className="wordy-points">
                      <b>{row.points}</b> {row.points === 1 ? 'pt' : 'pts'}
                    </span>
                  </li>
                ))}
              </ol>
            ) : (
              <p className="muted">No games yet</p>
            )
          }
        </DataState>
      </div>
    </div>
  );
}
