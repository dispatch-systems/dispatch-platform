import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { Delete } from 'lucide-react';
import type { WordyMark } from '../../../api/generated/WordyMark.js';
import type { GameServer } from '../../game/index.js';
import { KEYS, LETTERS, letterMarks } from './board.js';
import { useBoard } from './useBoard.js';
import { Results } from './Results.js';
import { Mark } from './Mark.js';
import './wordy.css';

const marked: Record<WordyMark, string> = {
  right: 'in the right place',
  elsewhere: 'in the word, elsewhere',
  absent: 'not in the word',
};

function describe(letter: string, mark: WordyMark, best?: WordyMark) {
  const meaning = mark === 'absent' && best !== 'absent' ? 'extra copy' : marked[mark];
  return `${letter}, ${meaning}`;
}

export function WordyGame({ server, contrast }: { server: GameServer; contrast: boolean }) {
  const { board, press, refresh } = useBoard(server);
  const { day, typed, fresh, invalid, failed, rejected } = board;
  const playing = day?.outcome === 'playing';
  const number = day?.number;
  const lastTile = useRef<HTMLSpanElement>(null);
  const [revealed, setRevealed] = useState<string>();
  const finishing = day?.result && fresh !== undefined ? day.day : undefined;
  const revealing = finishing !== undefined && revealed !== finishing;
  const showKeys = playing || revealing;

  // A restored board has no fresh row. Reduced motion has no animations to wait
  // for, and cancelling one (e.g. changing that preference) also finishes the reveal.
  useLayoutEffect(() => {
    if (!finishing || !revealing) return;
    let current = true;
    const animations = lastTile.current?.getAnimations() ?? [];
    void Promise.allSettled(animations.map((animation) => animation.finished)).then(() => {
      if (current) setRevealed(finishing);
    });
    return () => {
      current = false;
    };
  }, [finishing, revealing]);

  useEffect(() => {
    if (number) server.puzzle(number);
  }, [number, server]);
  useEffect(() => {
    if (!day?.result) return;
    window.addEventListener('focus', refresh);
    return () => window.removeEventListener('focus', refresh);
  }, [day?.result, refresh]);
  useEffect(() => {
    const key = (event: KeyboardEvent) => {
      if (!playing || event.ctrlKey || event.metaKey || event.altKey) return;
      if (event.key === 'Enter') {
        if (event.target instanceof HTMLButtonElement && !event.target.closest('.wordy-keys'))
          return;
        event.preventDefault();
        if (event.repeat) return;
      }
      press(event.key);
    };
    window.addEventListener('keydown', key);
    return () => window.removeEventListener('keydown', key);
  }, [playing, press]);

  const retry = (
    <button type="button" onClick={refresh}>
      Retry loading
    </button>
  );
  if (!day)
    return (
      <div className="wordy-said" role="status">
        {failed ? retry : 'Loading…'}
      </div>
    );
  const known = letterMarks(day);
  const keys = revealing ? letterMarks({ guesses: day.guesses.slice(0, -1) }) : known;
  const rows = Array.from({ length: day.limit }, (_, row) => day.guesses[row]);
  return (
    <main className={showKeys ? 'wordy' : 'wordy wordy-finished'} data-contrast={contrast}>
      {showKeys ? (
        <div className="wordy-said" role="status">
          {failed ? retry : invalid ? 'Not a word' : board.unsent ? 'Try again' : ''}
        </div>
      ) : (
        <Results
          day={day}
          server={server}
          contrast={contrast}
          retry={failed ? refresh : undefined}
        />
      )}
      <div className="wordy-board">
        {rows.map((guess, row) => {
          const open = !guess && row === day.guesses.length && playing;
          const word = guess?.word ?? (open ? typed : '');
          return (
            <div
              key={open ? `open-${rejected ?? 0}` : row}
              className={`wordy-row${open && rejected ? ' refused' : ''}${
                row === fresh ? (day.outcome === 'solved' ? ' fresh solved' : ' fresh') : ''
              }`}
            >
              {Array.from({ length: LETTERS }, (_, at) => (
                <span
                  key={at}
                  ref={row === fresh && at === LETTERS - 1 ? lastTile : undefined}
                  role="img"
                  className={`wordy-cell ${guess?.marks[at] ?? (word[at] ? 'typed' : '')}`}
                  aria-label={
                    guess
                      ? describe(guess.word[at]!, guess.marks[at]!, known.get(guess.word[at]!))
                      : (word[at] ?? 'empty')
                  }
                >
                  {word[at]}
                  {contrast && <Mark mark={guess?.marks[at]} />}
                </span>
              ))}
            </div>
          );
        })}
      </div>
      {showKeys && (
        <div className="wordy-keys" inert={revealing}>
          {KEYS.map((letters, row) => (
            <div key={letters}>
              {row === 2 && (
                <button type="button" className="wide" onClick={() => press('Enter')}>
                  Enter
                </button>
              )}
              {[...letters].map((letter) => (
                <button
                  type="button"
                  key={letter}
                  className={keys.get(letter) ?? ''}
                  aria-label={keys.has(letter) ? `${letter}, ${marked[keys.get(letter)!]}` : letter}
                  onClick={() => press(letter)}
                >
                  {letter}
                  {contrast && <Mark mark={keys.get(letter)} />}
                </button>
              ))}
              {row === 2 && (
                <button
                  type="button"
                  className="wide"
                  aria-label="Delete"
                  onClick={() => press('Backspace')}
                >
                  <Delete size={18} />
                </button>
              )}
            </div>
          ))}
        </div>
      )}
    </main>
  );
}
