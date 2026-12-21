import { useEffect } from 'react';
import { Delete, Lightbulb, Lock, LockOpen } from 'lucide-react';
import { Modal } from '../../../../../core/shell/frontend/ui/Modal.js';
import '../../../../../core/shell/frontend/ui/modal.css';
import type { GameServer } from '../../game/index.js';
import { Attempt } from './Attempt.js';
import { useVault } from './useVault.js';
import './vault.css';

const digits = [...'1234567890'];

function Entry({
  code,
  select,
  active,
  won,
}: {
  code: string;
  select?: (at: number) => void;
  active?: number;
  won: boolean;
}) {
  return (
    <div className="vault-entry" data-won={won}>
      {[...code].map((digit, i) =>
        select ? (
          <button
            type="button"
            key={i}
            data-empty={digit === '-'}
            aria-pressed={active === i}
            aria-label={`Digit ${i + 1}${digit === '-' ? '' : ', ' + digit}`}
            onClick={() => select(i)}
          >
            {digit === '-' ? '–' : digit}
          </button>
        ) : (
          <b key={i}>{digit}</b>
        ),
      )}
    </div>
  );
}

export function VaultGame({ server }: { server: GameServer }) {
  const {
    board,
    code,
    cursor,
    select,
    enter,
    erase,
    unlock,
    panel,
    setPanel,
    busy,
    error,
    again,
    hint,
  } = useVault(server);
  const close = () => setPanel(undefined);
  useEffect(() => {
    if (!board || board.answer || busy || panel) return;
    function press(event: KeyboardEvent) {
      if (event.altKey || event.ctrlKey || event.metaKey || event.defaultPrevented) return;
      if (digits.includes(event.key)) enter(event.key);
      else if (event.key === 'Backspace') erase();
      else if (event.key === 'Enter') {
        if (
          event.target instanceof HTMLButtonElement &&
          !event.target.closest('.vault-keys, .vault-entry')
        )
          return;
        if (!event.repeat) unlock();
      } else return;
      event.preventDefault();
    }
    window.addEventListener('keydown', press);
    return () => window.removeEventListener('keydown', press);
  });
  const failure = error && (
    <div className="vault-error" role="alert">
      {error}
      {again && (
        <button type="button" className="text-button" onClick={again}>
          Retry
        </button>
      )}
    </div>
  );
  if (!board) return <main className="vault">{failure || <p role="status">Loading…</p>}</main>;
  const { answer, points, guesses, limit, hints, hintLimit } = board;
  const left = limit - guesses.length;
  const remaining = hintLimit - hints.length;
  const won = !!points;
  const outcome = won ? 'Vault opened' : 'Locked out';
  const score = (
    <span>
      {points} {points === 1 ? 'point' : 'points'} · {guesses.length}/{limit} attempts ·{' '}
      {hints.length} {hints.length === 1 ? 'hint' : 'hints'}
    </span>
  );
  const leaderboard = (
    <button
      type="button"
      className="primary"
      onClick={() => {
        close();
        server.leaderboard();
      }}
    >
      Leaderboard
    </button>
  );
  return (
    <main className="vault">
      <section className="vault-board">
        {answer && (
          <div className="vault-summary" data-won={won}>
            <h2>{outcome}</h2>
            {score}
          </div>
        )}
        <Entry
          code={answer ?? code}
          won={won}
          active={cursor}
          select={answer ? undefined : select}
        />
        {failure}
        <div className="vault-row">
          <strong role="status" className={!answer && left === 1 ? 'vault-last' : ''}>
            {answer ? 'Attempts' : left === 1 ? '1 attempt left' : left + ' attempts left'}
          </strong>
          {(!answer || hints.length > 0) && (
            <button
              type="button"
              className="text-button"
              disabled={busy}
              onClick={() => setPanel(hints.length ? 'history' : 'offer')}
            >
              <Lightbulb size={16} />
              {hints.length ? `Hints (${hints.length})` : 'Hint'}
            </button>
          )}
          {answer && !hints.length && (
            <button type="button" className="text-button" onClick={() => setPanel('result')}>
              Results
            </button>
          )}
        </div>
        <div className="vault-history" aria-live="polite">
          {guesses.map((guess) => (
            <Attempt key={guess.code} guess={guess} />
          ))}
        </div>
        {answer ? (
          <div className="vault-actions">
            <button type="button" onClick={() => server.statistics()}>
              Statistics
            </button>
            {leaderboard}
          </div>
        ) : (
          <div className="vault-keys">
            {digits.slice(0, 9).map((digit) => (
              <button
                type="button"
                className="vault-digit"
                key={digit}
                disabled={busy}
                onClick={() => enter(digit)}
              >
                {digit}
              </button>
            ))}
            <button type="button" aria-label="Backspace" disabled={busy} onClick={erase}>
              <Delete size={21} />
            </button>
            <button
              type="button"
              className="vault-digit"
              disabled={busy}
              onClick={() => enter('0')}
            >
              0
            </button>
            <button type="button" className="primary" disabled={busy} onClick={unlock}>
              <Lock size={15} />
              Unlock
            </button>
          </div>
        )}
      </section>
      {panel === 'offer' && (
        <Modal title="Use a hint?" onClose={close} dismissible={!busy}>
          <p>
            {remaining} {remaining === 1 ? 'hint' : 'hints'} remaining · −2 points
          </p>
          <div className="vault-actions">
            <button type="button" disabled={busy} onClick={close}>
              Cancel
            </button>
            <button type="button" className="primary" disabled={busy} onClick={hint}>
              Reveal hint
            </button>
          </div>
        </Modal>
      )}
      {panel === 'history' && (
        <Modal title="Hints" onClose={close}>
          {hints.map((text, i) => (
            <div className="vault-hint" key={text}>
              <small>Hint {i + 1}</small>
              <p>{text}</p>
            </div>
          ))}
          <div className="vault-actions">
            <button type="button" onClick={close}>
              Close
            </button>
            {remaining > 0 && !answer && (
              <button type="button" className="primary" onClick={() => setPanel('offer')}>
                Use another hint
              </button>
            )}
          </div>
        </Modal>
      )}
      {(panel === 'revealed' || panel === 'known' || panel === 'roll') && (
        <Modal
          title={
            panel === 'roll'
              ? 'New vault'
              : panel === 'known'
                ? 'One code left'
                : `Hint ${hints.length} of ${hintLimit}`
          }
          onClose={close}
        >
          <p>
            {panel === 'roll'
              ? 'Today’s vault is ready.'
              : panel === 'known'
                ? 'Only one code fits. No points deducted.'
                : hints.at(-1)}
          </p>
          <div className="vault-actions">
            <button type="button" className="primary" onClick={close}>
              {panel === 'roll' ? 'Open vault' : 'Got it'}
            </button>
          </div>
        </Modal>
      )}
      {answer && panel === 'result' && (
        <Modal title={'Vault #' + String(board.number).padStart(3, '0')} onClose={close}>
          <div className="vault-summary" data-won={won}>
            {won ? <LockOpen size={26} /> : <Lock size={26} />}
            <h2>{outcome}</h2>
            <Entry code={answer} won={won} />
            <dl className="vault-counts">
              <div>
                <dt>Attempts</dt>
                <dd>
                  {guesses.length}/{limit}
                </dd>
              </div>
              <div>
                <dt>Hints</dt>
                <dd>{hints.length}</dd>
              </div>
              <div>
                <dt>Points</dt>
                <dd>{points}</dd>
              </div>
              <div>
                <dt>Streak</dt>
                <dd>{board.streak}</dd>
              </div>
            </dl>
          </div>
          <div className="vault-actions">
            <button type="button" onClick={close}>
              Review attempts
            </button>
            {leaderboard}
          </div>
          <p className="vault-next">Next vault at midnight Pacific</p>
        </Modal>
      )}
    </main>
  );
}
