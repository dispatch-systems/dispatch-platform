import { Flame } from 'lucide-react';
import { useState } from 'react';
import { DataState } from '../../../../core/shell/frontend/ui/index.js';
import { useGameLeaderboard } from '../../api/client.js';
import type { GameStanding } from '../../api/generated/GameStanding.js';
import { pacificDay, useRollover } from './rollover.js';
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
] as const satisfies readonly (readonly [keyof GameStanding, string])[];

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
    <div className="games-choice" role="group" aria-label={label}>
      {options.map(([id, text]) => (
        <button key={id} type="button" aria-pressed={value === id} onClick={() => onChange(id)}>
          {text}
        </button>
      ))}
    </div>
  );
}

/**
 * A daily game's leaderboard, as the Games page shows it: the member's standing, then the players. It
 * is drawn whole from the first, so nothing moves as its numbers and players arrive.
 */
export function DailyLeaderboard({
  game,
  revision,
}: {
  game: 'wordy' | 'huey' | 'vault' | 'categories' | 'slice' | 'pin-city';
  revision: number;
}) {
  const [period, setPeriod] = useState<(typeof periods)[number][0]>('today');
  const [scope, setScope] = useState<(typeof scopes)[number][0]>('dsp');
  const { data, stale, error, paused, refresh } = useGameLeaderboard(
    game,
    period,
    scope,
    pacificDay(),
    revision,
  );
  useRollover(refresh);
  // The last choice's players stay until those of a new one arrive, while they can.
  const shown = data ?? (paused ? undefined : stale);
  return (
    <div className="games-leaderboard">
      <dl>
        {standing.map(([key, label]) => (
          <div key={key}>
            <dt>{label}</dt>
            <dd>{(data ?? stale)?.mine[key]}</dd>
          </div>
        ))}
      </dl>
      <div className="games-choices">
        <Choice label="Period" value={period} options={periods} onChange={setPeriod} />
        <Choice label="Players" value={scope} options={scopes} onChange={setScope} />
      </div>
      <div className="games-players" aria-busy={Boolean(stale)}>
        <DataState data={shown} error={error} retry={refresh}>
          {({ rows }) =>
            rows.length ? (
              <ol>
                {rows.map((row, place) => (
                  // A row names no one but by what it shows, so its place is all that tells it apart.
                  <li key={place} data-you={row.you} data-rank={row.rank}>
                    <span className="games-rank">{row.rank}</span>
                    <span className="games-player">
                      <b>{row.name}</b>
                      {row.dsp && <small>{row.dsp}</small>}
                      {row.you && <em>You</em>}
                    </span>
                    {row.streak > 0 && (
                      <span className="games-streak">
                        <Flame size={14} aria-hidden="true" />
                        {row.streak}
                        <span> day streak</span>
                      </span>
                    )}
                    <span className="games-points">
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
