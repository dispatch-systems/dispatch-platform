import { Trophy } from 'lucide-react';
import { useState } from 'react';
import type { PinCity } from '../../../api/generated/PinCity.js';
import type { PinCityResult } from '../../../api/generated/PinCityResult.js';
import type { GameServer } from '../../game/index.js';
import { Summary } from '../../game/Rounds.js';
import { away, Map } from './Map.js';
import type { PinScore } from './share.js';
import './results.css';

export function Results({
  day,
  result,
  server,
}: {
  day: PinCity;
  result: PinCityResult;
  server: GameServer;
}) {
  const { number, rounds, resetsAt } = day;
  const scores = rounds.map((round) => round.points);
  const best = Math.max(...scores);
  const [turn, setTurn] = useState(() => scores.indexOf(best));
  const { city, state, miles } = rounds[turn]!;
  return (
    <div className="results">
      <section>
        <div className="title">
          <h2>
            {city}, {state}
          </h2>
          <span>{away(miles)}</span>
        </div>
        <Map rounds={rounds} shown={turn} />
        <div className="strip">
          {rounds.map((round, i) => (
            <button
              key={i}
              type="button"
              aria-pressed={i === turn}
              aria-label={`Round ${i + 1}, ${round.city}, ${round.points} points`}
              onClick={() => setTurn(i)}
            >
              <b>
                {best > 0 && round.points === best && <Trophy size={13} aria-hidden="true" />}
                {round.points}
              </b>
              <span>{round.miles} mi</span>
            </button>
          ))}
        </div>
      </section>
      <Summary
        game="Pin City"
        done="All pinned"
        scores={scores}
        result={result}
        resetsAt={resetsAt}
        share={
          {
            number,
            streak: result.streak,
            scores,
            miles: rounds.map((round) => round.miles),
          } satisfies PinScore
        }
        server={server}
      />
    </div>
  );
}
