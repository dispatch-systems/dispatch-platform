import type { WordyMark } from '../../../api/generated/WordyMark.js';
import './wordy.css';

// What each mark means, shown on a word of its own.
const marks: { word: string; at: number; mark: WordyMark; means: string }[] = [
  { word: 'stone', at: 0, mark: 'right', means: 'Green: S is in the right place.' },
  { word: 'plant', at: 1, mark: 'elsewhere', means: 'Yellow: L is in the word, in another place.' },
  { word: 'bakes', at: 2, mark: 'absent', means: 'Dark: K is not in the word.' },
];

/** How Wordy is played, as the Games page shows it. */
export function HowToPlay() {
  return (
    <div className="wordy-guide">
      <p>Guess the word in six tries.</p>
      {marks.map(({ word, at, mark, means }) => (
        <div key={mark}>
          <div className="wordy-row" aria-hidden="true">
            {[...word].map((letter, each) => (
              <span key={each} className={`wordy-cell ${each === at ? mark : ''}`}>
                {letter}
              </span>
            ))}
          </div>
          <p>{means}</p>
        </div>
      ))}
      <p className="muted">A new word every day, the same for everyone at your DSP.</p>
    </div>
  );
}
