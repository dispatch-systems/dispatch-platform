import { Contrast } from 'lucide-react';
import type { WordyMark } from '../../../api/generated/WordyMark.js';
import { Mark } from './Mark.js';
import './wordy.css';

// What each mark means, shown on a word of its own.
const marks: { word: string; at: number; mark: WordyMark; means: string }[] = [
  { word: 'stone', at: 0, mark: 'right', means: 'Green: S is in the right place.' },
  { word: 'plant', at: 1, mark: 'elsewhere', means: 'Yellow: L is in the word, in another place.' },
  { word: 'bakes', at: 2, mark: 'absent', means: 'Dark: K is not in the word.' },
];

/** How Wordy is played, as the Games page shows it. */
export function HowToPlay({
  contrast,
  toggleContrast,
}: {
  contrast: boolean;
  toggleContrast: () => void;
}) {
  return (
    <div className="wordy-guide" data-contrast={contrast}>
      <p>Guess the word in six tries.</p>
      {marks.map(({ word, at, mark, means }) => (
        <div key={mark}>
          <div className="wordy-row" aria-hidden="true">
            {[...word].map((letter, each) => (
              <span key={each} className={`wordy-cell ${each === at ? mark : ''}`}>
                {letter}
                {contrast && each === at && <Mark mark={mark} />}
              </span>
            ))}
          </div>
          <p>{contrast ? means.split(': ')[1] : means}</p>
        </div>
      ))}
      <p className="muted">A new word every day, the same for everyone at your DSP.</p>
      <button type="button" aria-pressed={contrast} onClick={toggleContrast}>
        <Contrast size={17} />
        High contrast
      </button>
    </div>
  );
}
