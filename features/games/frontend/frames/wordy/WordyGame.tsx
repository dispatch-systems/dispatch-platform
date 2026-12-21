import { useEffect } from 'react';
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
  const rows = Array.from({ length: day.limit }, (_, row) => day.guesses[row]);
  return (
    <main className={playing ? 'wordy' : 'wordy wordy-finished'} data-contrast={contrast}>
      {playing ? (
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
      {playing && (
        <div className="wordy-keys">
          {KEYS.map((letters, row) => (
            <div key={letters}>
              {row === 2 && (
                <button
                  type="button"
                  className="wide"

                  onClick={() => press('Enter')}
                >
                  Enter
                </button>
              )}
              {[...letters].map((letter) => (
                <button
                  type="button"
                  key={letter}
                  className={known.get(letter) ?? ''}

                  aria-label={
                    known.has(letter) ? `${letter}, ${marked[known.get(letter)!]}` : letter
                  }
                  onClick={() => press(letter)}
                >
                  {letter}
                  {contrast && <Mark mark={known.get(letter)} />}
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
