import type { VaultGuess } from '../../../api/generated/VaultGuess.js';
import './attempt.css';

export function Attempt({ guess }: { guess: VaultGuess }) {
  const { code, placed, misplaced } = guess;
  return (
    <div className="vault-attempt" data-opened={placed === 4}>
      <span className="vault-tiles">
        {[...code].map((digit) => (
          <b key={digit}>{digit}</b>
        ))}
      </span>
      <div className="vault-feedback">
        {placed > 0 && <span>{placed} placed</span>}
        {misplaced > 0 && <span className="vault-misplaced">{misplaced} misplaced</span>}
        {!placed && !misplaced && <span className="vault-none">No matches</span>}
      </div>
    </div>
  );
}
