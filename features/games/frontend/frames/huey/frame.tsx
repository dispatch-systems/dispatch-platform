import { Star } from 'lucide-react';
import { useCallback, useEffect, useState } from 'react';
import type { Huey } from '../../../api/generated/Huey.js';
import type { HueyRound } from '../../../api/generated/HueyRound.js';
import { GameRefused, type GameServer, startGame } from '../../game/index.js';
import { Picker } from './Picker.js';
import './huey.css';

function Comparison({ round, last, next }: { round: HueyRound; last: boolean; next: () => void }) {
  return (
    <div className="comparison">
      <h2>{round.name}</h2>
      <div className="pair">
        {[round.guess, round.target].map((hex, i) => (
          <div key={i}>
            <div className="sample" style={{ backgroundColor: '#' + hex }} />
            <b>{i ? 'Target' : 'Your guess'}</b>
            <code>#{hex}</code>
          </div>
        ))}
      </div>
      <p className="score" role="status">
        {round.points} <small>/ 100</small>
      </p>
      <button type="button" className="primary" onClick={next}>
        {last ? 'View results' : 'Next color'}
      </button>
    </div>
  );
}

function Results({
  rounds,
  total,
  open,
}: {
  rounds: HueyRound[];
  total: number;
  open: () => void;
}) {
  return (
    <div className="results">
      <p className="score" role="status">
        {total} <small>/ 500</small>
      </p>
      {(['guess', 'target'] as const).map((key) => (
        <div className="strip" key={key}>
          <h2>{key === 'guess' ? 'Your palette' : 'Targets'}</h2>
          {rounds.map((round) => (
            <div key={round.name}>
              <div
                className="sample"
                role="img"
                title={round.name + ' #' + round[key]}
                aria-label={round.name + ' #' + round[key]}
                style={{ backgroundColor: '#' + round[key] }}
              />
              {key === 'target' && <b>{round.points}</b>}
            </div>
          ))}
        </div>
      ))}
      <button type="button" className="primary" onClick={open}>
        Leaderboard
      </button>
    </div>
  );
}

function HueyGame({ server }: { server: GameServer }) {
  const [day, setDay] = useState<Huey>();
  const [revealed, setRevealed] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState(false);
  const refresh = useCallback(async () => {
    setError(false);
    try {
      const saved = await server.read<Huey>('today');
      setDay(saved);
      setRevealed(false);
    } catch {
      setError(true);
    }
  }, [server]);
  useEffect(() => {
    void refresh();
  }, [refresh]);

  async function reveal(hex: string) {
    if (!day || busy) return;
    setBusy(true);
    setError(false);
    try {
      const saved = await server.send<Huey>('guess', {
        day: day.day,
        turn: day.rounds.length,
        hex,
      });
      setDay(saved);
      setRevealed(true);
    } catch (e) {
      if (e instanceof GameRefused && e.code === 'huey_moved') await refresh();
      else setError(true);
    } finally {
      setBusy(false);
    }
  }
  if (!day)
    return (
      <main className="huey">
        {error ? (
          <button type="button" onClick={() => void refresh()}>
            Retry
          </button>
        ) : (
          <p role="status">Loading…</p>
        )}
      </main>
    );
  const { rounds, name } = day;
  const last = revealed ? rounds.at(-1) : undefined;
  const number = rounds.length + (last ? 0 : 1);
  const total = rounds.reduce((sum, r) => sum + r.points, 0);
  return (
    <main className="huey">
      <div className="board">
        <div className="progress">
          <div>
            {name || last ? (
              <>
                Round {number} <span>/ 5</span>
              </>
            ) : (
              'Complete'
            )}
          </div>
          <div className="steps" aria-hidden="true">
            {Array.from({ length: 5 }, (_, i) => {
              const round = rounds[i];
              return (
                <i
                  key={i}
                  className={i === number - 1 && (last || name) ? 'current' : ''}
                  style={{ backgroundColor: round ? '#' + round.target : undefined }}
                />
              );
            })}
          </div>
          <div className="points">
            <Star size={17} aria-hidden="true" />
            {total} <span>pts</span>
          </div>
        </div>
        {last ? (
          <Comparison round={last} last={!name} next={() => setRevealed(false)} />
        ) : name ? (
          <Picker
            key={day.day + '-' + number}
            name={name}
            busy={busy}
            reveal={(hex) => void reveal(hex)}
          />
        ) : (
          <Results rounds={rounds} total={total} open={() => server.leaderboard()} />
        )}
        {error && <p role="alert">Couldn’t save. Try again.</p>}
      </div>
    </main>
  );
}
startGame((server) => <HueyGame server={server} />);
