import { ChevronRight, CircleCheck, Crosshair, Flame, Share2, Star, Trophy } from 'lucide-react';
import { Countdown } from './DailyResult.js';
import type { GameShare } from './calls.js';
import type { GameServer } from './index.js';
import './rounds.css';

// What games of five rounds, 100 points each, share: the line above a round, and what the
// day came to.

/** Which round it is and the points so far, each round done filled with its `fills`. */
export function Progress({
  round,
  total,
  fills,
}: {
  round: number;
  total: number;
  fills: string[];
}) {
  return (
    <div className="rounds-progress">
      <div>
        Round {round} <span>/ 5</span>
      </div>
      <div className="steps" aria-hidden="true">
        {Array.from({ length: 5 }, (_, i) => (
          <i
            key={i}
            className={i === round - 1 ? 'current' : ''}
            style={{ background: fills[i] }}
          />
        ))}
      </div>
      <div className="points">
        <Star size={17} aria-hidden="true" />
        {total} <span>pts</span>
      </div>
    </div>
  );
}

export function Summary({
  game,
  done,
  scores,
  result,
  resetsAt,
  share,
  server,
}: {
  game: string;
  /** What the player has done, now that the day is over. */
  done: string;
  scores: number[];
  result: { streak: number; rank: number | null };
  resetsAt: number;
  share: GameShare;
  server: GameServer;
}) {
  const rank = result.rank ? '#' + result.rank : 'Unranked';
  return (
    <section className="rounds-summary">
      <div className="done">
        <CircleCheck size={20} />
        {done}
      </div>
      <p className="score" role="status">
        {scores.reduce((sum, points) => sum + points, 0)} <small>/ 500</small>
      </p>
      <div className="stats">
        <div>
          <b>
            <Crosshair size={18} />
            {Math.max(...scores)}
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
        <button type="button" className="primary" onClick={() => server.share(share)}>
          <Share2 size={17} />
          Share result
        </button>
        <button type="button" onClick={() => server.leaderboard()}>
          <Trophy size={17} />
          Leaderboard
        </button>
      </div>
      <Countdown game={game} reset={resetsAt} />
    </section>
  );
}
