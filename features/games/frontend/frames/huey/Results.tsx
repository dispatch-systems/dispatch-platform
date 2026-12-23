import { Trophy } from 'lucide-react';
import { useState, type ReactNode } from 'react';
import type { Huey } from '../../../api/generated/Huey.js';
import type { DailyResult } from '../../../api/generated/DailyResult.js';
import type { GameServer } from '../../game/index.js';
import { Summary } from '../../game/Rounds.js';
import type { RoundScores } from '../../game/scores.js';
import './results.css';

type Props = {
  day: Huey;
  result: DailyResult;
  server: GameServer;
  reportButton: (turn: number) => ReactNode;
};

export function Results({ day, result, server, reportButton }: Props) {
  const { rounds } = day;
  const scores = rounds.map((round) => round.points);
  const best = Math.max(...scores);
  const [turn, setTurn] = useState(() => scores.indexOf(best));
  return (
    <div className="results">
      <section className="palette">
        <div className="title">
          <h2>Your palette</h2>
          <span>
            <Trophy size={16} />
            Best · {rounds[scores.indexOf(best)]!.name}
          </span>
        </div>
        <div className="rounds">
          <div className="labels">
            <span>Color name</span>
            <span>Your guess</span>
            <span>Answer</span>
            <span>Pts</span>
          </div>
          {rounds.map((round, i) => (
            <button
              key={i}
              type="button"
              aria-pressed={turn === i}
              onClick={() => setTurn(i)}
              aria-label={`Round ${i + 1}, ${round.name}, ${round.points} points${round.points === best ? ', best match' : ''}, your guess #${round.guess}, answer #${round.target}`}
            >
              <span className="name">
                <small>Round {i + 1}</small>
                {round.name}
              </span>
              <span className="swatches">
                <span
                  role="img"
                  aria-label={`Your guess #${round.guess}`}
                  style={{ backgroundColor: '#' + round.guess }}
                />
                <span
                  role="img"
                  aria-label={`Answer #${round.target}`}
                  style={{ backgroundColor: '#' + round.target }}
                />
              </span>
              <b>
                {round.points === best && <Trophy size={14} aria-hidden="true" />}
                {round.points}
              </b>
              {turn === i && (
                <>
                  <code>#{round.guess}</code>
                  <code>#{round.target}</code>
                </>
              )}
            </button>
          ))}
        </div>
        {reportButton(turn)}
      </section>
      <Summary
        game="Huey"
        done="Palette complete"
        scores={scores}
        result={result}
        resetsAt={day.resetsAt}
        share={{ number: day.number, scores, streak: result.streak } satisfies RoundScores}
        server={server}
      />
    </div>
  );
}
