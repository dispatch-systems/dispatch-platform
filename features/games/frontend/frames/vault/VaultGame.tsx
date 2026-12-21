import { useEffect, useState } from 'react';
import { Delete, Lightbulb, Lock, LockOpen } from 'lucide-react';
import { Modal } from '../../../../../core/shell/frontend/ui/Modal.js';
import '../../../../../core/shell/frontend/ui/modal.css';
import type { GameServer } from '../../game/index.js';
import { Attempt } from './Attempt.js';
import { clear, replace } from './draft.js';
import { useVault } from './useVault.js';
import './vault.css';

const digits = [...'0123456789'];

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
  const { board, input, edit, unlock, panel, setPanel, busy, error, again, hint } =
    useVault(server);
  const [cursor, setCursor] = useState(0);
  const { code, notes } = input;
  const close = () => setPanel(undefined);
  const pick = (at: number) => {
    if (!busy) {
      setCursor(at);
      setPanel('picker');
    }
  };
  function enter(d: string) {
    if (busy) return;
    const at = panel === 'picker' ? cursor : code.indexOf('-');
    if (at < 0) return;
    const value = replace(code, at, d);
    edit({ code: value });
    const next = value.indexOf('-', at + 1);
    if (!value.includes('-')) close();
    else setCursor(next < 0 ? value.indexOf('-') : next);
  }
  function erase() {
    const at = panel === 'picker' ? cursor : code.search(/[0-9](?=-*$)/);
    if (at < 0) return;
    const remove = code[at] === '-' ? Math.max(0, at - 1) : at;
    setCursor(remove);
    edit({ code: replace(code, remove, '-') });
  }
  function submit() {
    if (code.includes('-')) pick(code.indexOf('-'));
    else unlock();
  }
  useEffect(() => {
    if (!board || board.answer || busy || (panel && panel !== 'picker')) return;
    function press(event: KeyboardEvent) {
      if (event.altKey || event.ctrlKey || event.metaKey || event.defaultPrevented) return;
      if (digits.includes(event.key)) enter(event.key);
      else if (event.key === 'Backspace') erase();
      else if (event.key === 'Enter' && !panel && !(event.target instanceof HTMLButtonElement))
        submit();
      else return;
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
        )}
        <Entry code={answer ?? code} won={won} select={answer ? undefined : pick} />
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
            <Attempt key={guess.code} guess={guess} notes={answer ? '' : notes} />
          ))}
        </div>
        {answer ? (
          <div className="vault-actions">
            <button type="button" onClick={() => server.show('statistics')}>
              Statistics
            </button>
            {leaderboard}
          </div>
        ) : (
          <>
            <div className="vault-row">
              <strong>Scratchpad</strong>
              <button type="button" className="text-button" onClick={() => edit({ notes: clear })}>
                Clear
              </button>
            </div>
            <div className="vault-keys">
              {digits.map((d, i) => (
                <button
                  type="button"
                  key={d}
                  data-mark={notes[i]}
                  aria-label={d + ', ' + ['undecided', 'out', 'in'][Number(notes[i])]}
                  onClick={() =>
                    edit({ notes: replace(notes, i, String((Number(notes[i]) + 1) % 3)) })
                  }
                >
                  {d}
                </button>
              ))}
            </div>
            <button type="button" className="primary vault-unlock" disabled={busy} onClick={submit}>
              <Lock size={17} />
              Unlock
            </button>
          </>
        )}
      </section>
      {panel === 'picker' && (
        <Modal title="Enter code" onClose={close}>
          <Entry code={code} select={pick} active={cursor} won={false} />
          <div className="vault-keys">
            {digits.map((d) => (
              <button type="button" key={d} onClick={() => enter(d)}>
                {d}
              </button>
            ))}
          </div>
          <div className="vault-actions">
            <button type="button" onClick={erase}>
              <Delete size={18} />
              Delete
            </button>
            <button type="button" className="primary" onClick={close}>
              Done
            </button>
          </div>
        </Modal>
      )}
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
