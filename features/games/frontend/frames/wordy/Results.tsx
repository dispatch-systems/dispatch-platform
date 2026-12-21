import { useEffect, useState } from 'react';
import {
  CalendarCheck2,
  ChevronRight,
  CircleCheck,
  Clock3,
  Flame,
  Share2,
  Sparkle,
  Trophy,
  Star,
} from 'lucide-react';
import type { Wordy } from '../../../api/generated/Wordy.js';
import type { GameServer } from '../../game/index.js';
import { shareResult, remaining } from './board.js';
import './results.css';

function Countdown({ reset }: { reset: number }) {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, []);
  return (
    <div className="wordy-countdown">
      <Clock3 size={15} /> Next Wordy <b>{remaining(reset, now)}</b>
    </div>
  );
}

/** On narrow screens the title sits above the grid and the stats replace the keys. */
export function Results({
  day,
  server,
  contrast,
  retry,
}: {
  day: Wordy;
  server: GameServer;
  contrast: boolean;
  retry?: () => void;
}) {
  const score = day.result;
  if (!score) return null;
  const won = day.outcome === 'solved';
  return (
    <>
      <div role="status" className="wordy-heading">
        <div className="wordy-medal" aria-hidden="true">
          {won ? (
            <>
              <Trophy size={31} />
              <Sparkle size={18} />
            </>
          ) : (
            <CalendarCheck2 size={31} />
          )}
        </div>
        <strong>
          {won ? (
            <>
              <CircleCheck size={22} />
              Solved in {day.guesses.length}/{day.limit}
            </>
          ) : (
            <>
              The word was{' '}
              <span role="img" aria-label={day.answer ?? ''}>
                {day.answer}
              </span>
            </>
          )}
        </strong>
      </div>
      <div className="wordy-result">
        <dl>
          <div>
            <dt>
              <Star size={17} />
              <span>Points</span>
            </dt>
            <dd>{score.points ? '+' + score.points : 0}</dd>
          </div>
          <div>
            <dt>
              <Flame size={17} />
              <span>Streak</span>
            </dt>
            <dd>
              {score.streak} {score.streak === 1 ? 'day' : 'days'}
            </dd>
          </div>
          <div>
            <dt>
              <Trophy size={17} />
              <span>DSP rank</span>
            </dt>
            <dd>
              <span className={score.rank ? undefined : 'unranked'}>
                {score.rank ? '#' + score.rank : 'Unranked'}
              </span>
              <button
                type="button"
                onClick={() => server.leaderboard()}
                aria-label="Today's DSP leaderboard"
              >
                {score.rank ? '#' + score.rank : 'Unranked'}
                <ChevronRight size={15} />
              </button>
            </dd>
          </div>
        </dl>
        {retry && (
          <button type="button" onClick={retry}>
            Retry loading
          </button>
        )}
        <div className="wordy-actions">
          <button
            type="button"
            className="primary"
            onClick={() => server.share(shareResult(day, contrast))}
          >
            <Share2 size={17} />
            Share result
          </button>
          <button type="button" onClick={() => server.leaderboard()}>
            <Trophy size={17} />
            Leaderboard
          </button>
        </div>
        <Countdown reset={day.resetsAt} />
      </div>
    </>
  );
}
