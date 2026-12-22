import { CalendarCheck2, CircleCheck, Sparkle, Trophy } from 'lucide-react';
import { DailyResult } from '../../game/DailyResult.js';
import type { Wordy } from '../../../api/generated/Wordy.js';
import type { GameServer } from '../../game/index.js';
import { shareResult } from './board.js';
import './results.css';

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
      <DailyResult
        game="Wordy"
        resetsAt={day.resetsAt}
        score={score}
        share={shareResult(day, contrast)}
        server={server}
        retry={retry}
      />
    </>
  );
}
