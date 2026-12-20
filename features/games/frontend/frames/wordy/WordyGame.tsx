import { useCallback, useEffect, useRef, useState } from 'react';
import { Delete } from 'lucide-react';
import type { Wordy } from '../../../api/generated/Wordy.js';
import type { WordyMark } from '../../../api/generated/WordyMark.js';
import { GameRefused, type GameServer } from '../../game/index.js';
import { KEYS, LETTERS, letterMarks, typing } from './board.js';
import './wordy.css';

const marked: Record<WordyMark, string> = {
  right: 'in the right place',
  elsewhere: 'in the word, elsewhere',
  absent: 'not in the word',
};

const notSent = 'That guess did not go through. Try again.';

export function WordyGame({ server }: { server: GameServer }) {
  const [day, setDay] = useState<Wordy>();
  const [typed, setTyped] = useState('');
  const [said, setSaid] = useState('');
  // The row the server has just marked, which shows its letters one after another.
  const [fresh, setFresh] = useState<number>();
  // The guess on its way to the server: its row stays as typed until the answer marks it.
  const sending = useRef(false);

  useEffect(() => {
    server.read<Wordy>('today').then(setDay, () => setSaid('Wordy could not load.'));
  }, [server]);
  // The board fell behind the day as the server keeps it: another day began, or a guess it
  // never showed was kept. It shows the day as it stands, and the guess takes no turn.
  const catchUp = useCallback(
    () =>
      server.read<Wordy>('today').then((now) => {
        setDay(now);
        setTyped('');
        setSaid('');
        setFresh(undefined);
      }),
    [server],
  );

  const playing = day?.outcome === 'playing';
  const press = useCallback(
    (key: string) => {
      if (!day || !playing || sending.current) return;
      if (key !== 'Enter') {
        setSaid('');
        setTyped((before) => typing(before, key));
        return;
      }
      if (typed.length < LETTERS) return;
      sending.current = true;
      server
        .send<Wordy>('guess', { word: typed, day: day.day, turn: day.guesses.length })
        .then(
          (next) => {
            setDay(next);
            setTyped('');
            setFresh(next.guesses.length - 1);
          },
          (error: unknown) => {
            const refused = error instanceof GameRefused ? error.code : '';
            if (refused === 'wordy_moved' || refused === 'wordy_over') return catchUp();
            setSaid(refused === 'not_a_word' ? 'Not a word' : notSent);
          },
        )
        .catch(() => setSaid(notSent))
        .finally(() => {
          sending.current = false;
        });
    },
    [catchUp, day, playing, server, typed],
  );
  useEffect(() => {
    const key = (event: KeyboardEvent) => {
      if (event.ctrlKey || event.metaKey || event.altKey) return;
      press(event.key);
    };
    window.addEventListener('keydown', key);
    return () => window.removeEventListener('keydown', key);
  }, [press]);

  if (!day) return <p className="wordy-said">{said}</p>;
  const known = letterMarks(day);
  const rows = Array.from({ length: day.limit }, (_, row) => day.guesses[row]);
  return (
    <main className="wordy">
      <p
        className={`wordy-said${playing ? '' : ` ${day.outcome}`}${
          fresh === undefined || playing ? '' : ' fresh'
        }`}
        role="status"
      >
        {day.outcome === 'solved' ? (
          'Solved'
        ) : day.outcome === 'missed' ? (
          <>
            The word was
            <span className="wordy-answer" role="img" aria-label={day.answer ?? ''}>
              {[...(day.answer ?? '')].map((letter, at) => (
                <span key={at} aria-hidden="true">
                  {letter}
                </span>
              ))}
            </span>
          </>
        ) : (
          said
        )}
      </p>
      <div className="wordy-board">
        {rows.map((guess, row) => {
          const open = !guess && row === day.guesses.length && playing;
          const word = guess?.word ?? (open ? typed : '');
          return (
            <div
              key={row}
              className={`wordy-row${open && said === 'Not a word' ? ' refused' : ''}${
                row === fresh ? (day.outcome === 'solved' ? ' fresh solved' : ' fresh') : ''
              }`}
            >
              {Array.from({ length: LETTERS }, (_, at) => (
                <span
                  key={at}
                  role="img"
                  className={`wordy-cell ${guess?.marks[at] ?? (word[at] ? 'typed' : '')}`}
                  aria-label={
                    guess ? `${guess.word[at]}, ${marked[guess.marks[at]!]}` : (word[at] ?? 'empty')
                  }
                >
                  {word[at]}
                </span>
              ))}
            </div>
          );
        })}
      </div>
      <div className="wordy-keys">
        {KEYS.map((letters, row) => (
          <div key={letters}>
            {row === 2 && (
              <button
                type="button"
                className="wide"
                disabled={!playing}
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
                disabled={!playing}
                aria-label={known.has(letter) ? `${letter}, ${marked[known.get(letter)!]}` : letter}
                onClick={() => press(letter)}
              >
                {letter}
              </button>
            ))}
            {row === 2 && (
              <button
                type="button"
                className="wide"
                aria-label="Delete"
                disabled={!playing}
                onClick={() => press('Backspace')}
              >
                <Delete size={18} />
              </button>
            )}
          </div>
        ))}
      </div>
    </main>
  );
}
