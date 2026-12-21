import './countdown.css';
import { useEffect, useState } from 'react';
import { Clock3 } from 'lucide-react';
/** The next midnight comes from the server, including 23- and 25-hour days. */
function remaining(reset: number, now: number) {
  const seconds = Math.max(0, Math.ceil((reset - now) / 1000));
  return [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, seconds % 60]
    .map((part) => String(part).padStart(2, '0'))
    .join(':');
}

export function Countdown({ reset, game }: { reset: number; game: string }) {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, []);
  return (
    <div className="game-countdown">
      <Clock3 size={15} /> Next {game} <b>{remaining(reset, now)}</b>
    </div>
  );
}
