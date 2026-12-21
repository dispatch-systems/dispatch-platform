import { ChevronRight, CircleCheck, Crosshair, Flame, Share2, Trophy } from 'lucide-react';
import { useState, type ReactNode } from 'react';
import type { Huey } from '../../../api/generated/Huey.js';
import type { HueyResult } from '../../../api/generated/HueyResult.js';
import type { GameServer } from '../../game/index.js';
import { Countdown } from '../../game/DailyResult.js';
import './results.css';

type Props = {
  day: Huey;
  result: HueyResult;
  total: number;
  server: GameServer;
  reportButton: (turn: number) => ReactNode;
};

export function Results({ day, result, total, server, reportButton }: Props) {
  const { rounds } = day;
  const scores = rounds.map((round) => round.points);
  const best = Math.max(...scores);
  const [turn, setTurn] = useState(() => scores.indexOf(best));
  const rank = result.rank ? '#' + result.rank : 'Unranked';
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
      <section className="summary">
        <div className="done">
          <CircleCheck size={20} />
          Palette complete
        </div>
        <p className="score" role="status">
          {total} <small>/ 500</small>
        </p>
        <div className="stats">
          <div>
            <b>
              <Crosshair size={18} />
              {best}
            </b>
            Best round
          </div>
          <div>
            <b>
              <Flame size={18} />
              {result.streak} {result.streak === 1 ? 'day' : 'days'}
            </b>
            Streak
          </div>
          <button
            type="button"
            onClick={() => server.leaderboard()}
            aria-label={rank + ", today's DSP leaderboard"}
          >
            <b className={result.rank ? '' : 'unranked'}>
              {result.rank && <Trophy size={18} />}
              {rank}
              <ChevronRight size={14} />
            </b>
            DSP rank
          </button>
        </div>
        <div className="buttons">
          <button
            type="button"
            className="primary"
            onClick={() => server.share({ number: day.number, scores, streak: result.streak })}
          >
            <Share2 size={17} />
            Share result
          </button>
          <button type="button" onClick={() => server.leaderboard()}>
            <Trophy size={17} />
            Leaderboard
          </button>
        </div>
        <Countdown game="Huey" reset={day.resetsAt} />
      </section>
    </div>
  );
}
