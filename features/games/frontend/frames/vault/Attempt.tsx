import type { VaultGuess } from '../../../api/generated/VaultGuess.js';
import './attempt.css';

export function Tiles({ code, notes = '' }: { code: string; notes?: string }) {
  return (
    <span className="vault-tiles">
      {[...code].map((d) => (
        <b key={d} data-mark={notes[Number(d)]}>
          {d}
        </b>
      ))}
    </span>
  );
}
export function Attempt({ guess, notes }: { guess: VaultGuess; notes?: string }) {
  const { code, placed, misplaced } = guess;
  return (
    <div className="vault-attempt">
      <Tiles code={code} notes={notes} />
      <div className="vault-feedback">
        {placed > 0 && <span>{placed} placed</span>}
        {misplaced > 0 && <span className="vault-misplaced">{misplaced} misplaced</span>}
        {!placed && !misplaced && <span className="vault-none">No matches</span>}
      </div>
    </div>
  );
}
