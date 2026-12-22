import { useEffect, useState } from 'react';
import { ChevronRight, Clock3, Flame, Share2, Star, Trophy } from 'lucide-react';
import type { GameShare } from './calls.js';
import type { GameServer } from './index.js';
import './daily-result.css';

/** The next midnight comes from the server, including 23- and 25-hour days. */
function remaining(reset: number, now: number) {
  const seconds = Math.max(0, Math.ceil((reset - now) / 1000));
  return [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, seconds % 60]
    .map((part) => String(part).padStart(2, '0'))
    .join(':');
}

export function Countdown({ game, reset }: { game: string; reset: number }) {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, []);
  return (
    <div className="daily-countdown">
      <Clock3 size={15} /> Next {game} <b>{remaining(reset, now)}</b>
    </div>
  );
}

export function DailyResult({
  game,
  resetsAt,
  score,
  share,
  server,
  retry,
}: {
  game: string;
  resetsAt: number;
  score: { points: number; streak: number; rank: number | null };
  share: GameShare;
  server: GameServer;
  retry?: () => void;
}) {
  const rank = score.rank ? '#' + score.rank : 'Unranked';
  return (
    <div className="daily-result">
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
            <span className={score.rank ? undefined : 'unranked'}>{rank}</span>
            <button
              type="button"
              onClick={() => server.leaderboard()}
              aria-label={`${rank}, today's DSP leaderboard`}
            >
              {rank}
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
      <div className="daily-actions">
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
    </div>
  );
}
