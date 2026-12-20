import { useCallback, useEffect, useRef, useState } from 'react';
import { Delete } from 'lucide-react';
import type { DailyWord } from '../../../api/generated/DailyWord.js';
import type { DailyWordMark } from '../../../api/generated/DailyWordMark.js';
import { GameRefused, type GameServer } from '../../game/index.js';
import { KEYS, LETTERS, letterMarks, typing } from './board.js';
import './daily-word.css';

const marked: Record<DailyWordMark, string> = {
  right: 'in the right place',
  elsewhere: 'in the word, elsewhere',
  absent: 'not in the word',
};

export function DailyWordGame({ server }: { server: GameServer }) {
  const [day, setDay] = useState<DailyWord>();
  const [typed, setTyped] = useState('');
  const [said, setSaid] = useState('');
  // The row the server has just marked, which shows its letters one after another.
  const [fresh, setFresh] = useState<number>();
  // The guess on its way to the server: its row stays as typed until the answer marks it.
  const sending = useRef(false);

  useEffect(() => {
    server.read<DailyWord>('today').then(setDay, () => setSaid('Daily Word could not load.'));
  }, [server]);

  const playing = day?.outcome === 'playing';
  const press = useCallback(
    (key: string) => {
      if (!playing || sending.current) return;
      if (key !== 'Enter') {
        setSaid('');
        setTyped((before) => typing(before, key));
        return;
      }
      if (typed.length < LETTERS) return;
      sending.current = true;
      server
        .send<DailyWord>('guess', { word: typed })
        .then(
          (next) => {
            setDay(next);
            setTyped('');
            setFresh(next.guesses.length - 1);
          },
          (error: unknown) =>
            setSaid(
              error instanceof GameRefused && error.code === 'not_a_word'
                ? 'Not a word'
                : 'That guess did not go through. Try again.',
            ),
        )
        .finally(() => {
          sending.current = false;
        });
    },
    [playing, server, typed],
  );
  useEffect(() => {
    const key = (event: KeyboardEvent) => {
      if (event.ctrlKey || event.metaKey || event.altKey) return;
      press(event.key);
    };
    window.addEventListener('keydown', key);
    return () => window.removeEventListener('keydown', key);
  }, [press]);

  if (!day) return <p className="daily-word-said">{said}</p>;
  const known = letterMarks(day);
  const rows = Array.from({ length: day.limit }, (_, row) => day.guesses[row]);
  return (
    <main className="daily-word">
      <p
        className={`daily-word-said${fresh === undefined || playing ? '' : ' fresh'}${
          day.outcome === 'missed' ? ' missed' : ''
        }`}
        role="status"
      >
        {day.outcome === 'solved' ? (
          'Solved'
        ) : day.outcome === 'missed' ? (
          <>
            The word was
            <span className="daily-word-answer" role="img" aria-label={day.answer ?? ''}>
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
      <div className="daily-word-board">
        {rows.map((guess, row) => {
          const open = !guess && row === day.guesses.length && playing;
          const word = guess?.word ?? (open ? typed : '');
          return (
            <div
              key={row}
              className={`daily-word-row${open && said === 'Not a word' ? ' refused' : ''}${
                row === fresh ? (day.outcome === 'solved' ? ' fresh solved' : ' fresh') : ''
              }`}
            >
              {Array.from({ length: LETTERS }, (_, at) => (
                <span
                  key={at}
                  role="img"
                  className={`daily-word-cell ${guess?.marks[at] ?? (word[at] ? 'typed' : '')}`}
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
      <div className="daily-word-keys">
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
