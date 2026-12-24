import { Trophy } from 'lucide-react';
import { useState } from 'react';
import type { Slice } from '../../../api/generated/Slice.js';
import type { DailyResult } from '../../../api/generated/DailyResult.js';
import type { GameServer } from '../../game/index.js';
import { Summary } from '../../game/Rounds.js';
import { ROUNDS, shareOf } from './cut.js';
import { percent, Pieces } from './Pieces.js';
import type { CutScore } from './share.js';
import './results.css';

export function Results({
  day,
  result,
  server,
}: {
  day: Slice;
  result: DailyResult;
  server: GameServer;
}) {
  const { number, rounds, resetsAt } = day;
  const scores = rounds.map((round) => round.points);
  const shares = rounds.map(shareOf);
  const best = Math.max(...scores);
  const [turn, setTurn] = useState(() => scores.indexOf(best));
  const { goal, name } = ROUNDS[turn]!;
  return (
    <div className="results">
      <section>
        <div className="title">
          <h2>{name}</h2>
          <span>{percent(Math.abs(shares[turn]! - goal))} off</span>
        </div>
        <svg className="board" viewBox="0 0 4000 4000" data-cut="true">
          <Pieces key={turn} round={rounds[turn]!} labelled />
        </svg>
        <div className="strip">
          {rounds.map((round, i) => (
            <button
              key={i}
              type="button"
              aria-pressed={i === turn}
              aria-label={`Round ${i + 1}, ${ROUNDS[i]!.name}, ${round.points} points`}
              onClick={() => setTurn(i)}
            >
              <svg viewBox="0 0 4000 4000">
                <Pieces round={round} />
              </svg>
              <b>
                {round.points === best && <Trophy size={13} aria-hidden="true" />}
                {round.points}
              </b>
            </button>
          ))}
        </div>
      </section>
      <Summary
        game="Slice"
        done="All sliced"
        scores={scores}
        result={result}
        resetsAt={resetsAt}
        share={{ number, streak: result.streak, scores, shares } satisfies CutScore}
        server={server}
      />
    </div>
  );
}
