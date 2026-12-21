import { CircleCheck } from 'lucide-react';
import type { Vault } from '../../../api/generated/Vault.js';
import { DailyResult } from '../../game/DailyResult.js';
import type { GameServer } from '../../game/index.js';
import './results.css';

// Group the counts in each row. The code, guesses and hint text stay private.
function shareResult(board: Vault) {
  const used = board.points ? board.guesses.length : 'X';
  const rows = board.guesses.map(
    ({ placed, misplaced }) =>
      '🟩'.repeat(placed) + '🟨'.repeat(misplaced) + '⬛'.repeat(4 - placed - misplaced),
  );
  const points = board.points === 1 ? '1 point' : board.points + ' points';
  const hints = board.hints.length === 1 ? '1 hint' : board.hints.length + ' hints';
  return `Vault #${String(board.number).padStart(3, '0')} · ${used}/${board.limit}\n\n${rows.join('\n')}\n\n${points} · ${hints}`;
}

export function Results({
  board,
  server,
  retry,
}: {
  board: Vault;
  server: GameServer;
  retry?: () => void;
}) {
  const { answer, points, rank, streak } = board;
  if (!answer || points === null) return null;
  return (
    <>
      <div role="status" className="vault-heading" data-opened={points > 0}>
        <h2>
          {points > 0 ? (
            <>
              <CircleCheck size={20} />
              Opened in {board.guesses.length}/{board.limit}
            </>
          ) : (
            'The code was'
          )}
        </h2>
        <div className="vault-answer" role="img" aria-label={answer}>
          {[...answer].map((digit) => (
            <b key={digit}>{digit}</b>
          ))}
        </div>
      </div>
      <DailyResult
        game="Vault"
        score={{ points, rank, streak }}
        resetsAt={board.resetsAt}
        server={server}
        share={shareResult(board)}
        retry={retry}
      />
    </>
  );
}
