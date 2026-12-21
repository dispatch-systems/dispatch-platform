import { useEffect } from 'react';
import { Delete, Lightbulb, Lock } from 'lucide-react';
import type { GameServer } from '../../game/index.js';
import { Results } from './Results.js';
import { Attempt } from './Attempt.js';
import { Dialog } from './Dialog.js';
import { useVault } from './useVault.js';
import './vault.css';

const digits = [...'1234567890'];

function Entry({
  code,
  select,
  active,
}: {
  code: string;
  select: (at: number) => void;
  active: number;
}) {
  return (
    <div className="vault-entry">
      {[...code].map((digit, i) => (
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
      ))}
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
  const { answer, guesses, limit, hints, hintLimit } = board;
  const left = limit - guesses.length;
  const remaining = hintLimit - hints.length;
  return (
    <main className="vault">
      <section className={answer ? 'vault-finished' : 'vault-board'}>
        {answer ? (
          <Results board={board} server={server} retry={again} />
        ) : (
          <>
            <Entry code={code} active={cursor} select={select} />
            {failure}
          </>
        )}
        <div className="vault-attempts">
          <div className="vault-row">
            <strong role="status" className={!answer && left === 1 ? 'vault-last' : ''}>
              {answer ? 'Attempts' : left === 1 ? '1 attempt left' : left + ' attempts left'}
            </strong>
            {answer && !hints.length ? (
              <span className="muted">0 hints</span>
            ) : (
              <button
                type="button"
                className="text-button"
                disabled={busy && !answer}
                onClick={() => setPanel(hints.length ? 'history' : 'offer')}
              >
                <Lightbulb size={16} />
                {answer
                  ? hints.length === 1
                    ? '1 hint'
                    : hints.length + ' hints'
                  : hints.length
                    ? `Hints (${hints.length})`
                    : 'Hint'}
              </button>
            )}
          </div>
          <div className="vault-history" aria-live="polite">
            {guesses.map((guess) => (
              <Attempt key={guess.code} guess={guess} />
            ))}
          </div>
        </div>
        {!answer && (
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
        <Dialog title="Use a hint?" onClose={close} dismissible={!busy}>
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
        </Dialog>
      )}
      {panel === 'history' && (
        <Dialog title="Hints" onClose={close}>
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
        </Dialog>
      )}
      {(panel === 'revealed' || panel === 'known' || panel === 'roll') && (
        <Dialog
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
        </Dialog>
      )}
    </main>
  );
}
