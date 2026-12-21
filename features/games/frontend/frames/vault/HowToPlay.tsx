import { Attempt, Tiles } from './Attempt.js';
import './guide.css';

export function HowToPlay() {
  return (
    <div className="vault-guide">
      <p>Find four different digits in six attempts. Zero can go first.</p>
      <Attempt guess={{ code: '2705', placed: 1, misplaced: 1 }} />
      <Attempt guess={{ code: '3961', placed: 0, misplaced: 2 }} />
      <Attempt guess={{ code: '4896', placed: 0, misplaced: 0 }} />
      <p>
        Placed means the right spot. Misplaced means the right digit in a different spot. You work
        out which digits they are.
      </p>
      <div className="vault-example">
        <Tiles code="386" notes="0001002000" />
        Out, undecided, in
      </div>
      <p>Tap a scratchpad digit to change its mark across your attempts.</p>
      <p className="muted">
        Start at 10 points. Each miss costs 1 and each of the three optional hints costs 2. A solve
        earns at least 1 point.
      </p>
    </div>
  );
}
