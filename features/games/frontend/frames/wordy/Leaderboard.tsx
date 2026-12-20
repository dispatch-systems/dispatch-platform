import { useState } from 'react';
import { DataState, Tabs } from '../../../../../core/shell/frontend/ui/index.js';
import { useWordyLeaderboard } from '../../../api/client.js';
import './leaderboard.css';

const periods = [
  ['today', 'Today'],
  ['month', 'This month'],
  ['all', 'All time'],
] as const;
const scopes = [
  ['all', 'All DSPs'],
  ['dsp', 'My DSP'],
] as const;

/** Wordy's leaderboard, as the Games page shows it: the member's standing, then the players. */
export function Leaderboard() {
  const [period, setPeriod] = useState<(typeof periods)[number][0]>('today');
  const [scope, setScope] = useState<(typeof scopes)[number][0]>('all');
  const { data, error, refresh } = useWordyLeaderboard(period, scope);
  return (
    <DataState data={data} error={error} retry={refresh}>
      {({ mine, rows }) => (
        <div className="wordy-leaderboard">
          <dl>
            {(
              [
                ['Streak', mine.streak],
                ['Best streak', mine.bestStreak],
                ['Played', mine.played],
                ['Points', mine.points],
              ] as const
            ).map(([label, value]) => (
              <div key={label}>
                <dt>{label}</dt>
                <dd>{value}</dd>
              </div>
            ))}
          </dl>
          <Tabs
            label="Period"
            value={period}
            onChange={(next) => setPeriod(next as typeof period)}
            items={periods.map((each) => [...each])}
            links={
              <div className="wordy-scope" role="group" aria-label="Players">
                {scopes.map(([id, label]) => (
                  <button
                    key={id}
                    type="button"
                    aria-pressed={scope === id}
                    onClick={() => setScope(id)}
                  >
                    {label}
                  </button>
                ))}
              </div>
            }
          />
          {rows.length ? (
            <ol>
              {rows.map((row, place) => (
                // A row names no one but by what it shows, so its place is all that tells it apart.
                <li key={place} data-you={row.you}>
                  <span>{row.rank}</span>
                  <span>
                    <b>{row.name}</b>
                    <small>{row.dsp}</small>
                  </span>
                  {row.streak > 0 && <span>{row.streak} day streak</span>}
                  <b>
                    {row.points} {row.points === 1 ? 'pt' : 'pts'}
                  </b>
                </li>
              ))}
            </ol>
          ) : (
            <p className="muted">No games yet</p>
          )}
        </div>
      )}
    </DataState>
  );
}
