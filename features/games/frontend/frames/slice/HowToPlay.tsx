import { ChevronRight, Star } from 'lucide-react';
import type { SliceRound } from '../../../api/generated/SliceRound.js';
import { ROUNDS } from './cut.js';
import { path, Pieces } from './Pieces.js';
import './guide.css';

// A fixed example, independent of today's shapes, drawn with the game's own pieces.
const example: SliceRound = {
  shape: [
    [361, 1175],
    [2878, 350],
    [3639, 2423],
    [1947, 3650],
    [678, 3100],
  ],
  line: [
    [-120, 2450],
    [4120, 1730],
  ],
  points: 70,
};

export function HowToPlay() {
  // The Games page shows this, on the device the game is played on.
  const touch = matchMedia('(pointer: coarse)').matches;
  const [[from, to], ends] = [example.line, touch ? [example.line[1]] : example.line];
  return (
    <div className="rounds-guide slice-guide">
      <div className="illustration" role="img" aria-label="A shape cut into two pieces">
        <svg viewBox="0 0 4000 4000">
          <polygon className="whole" points={path(example.shape)} />
          <line x1={from[0]} y1={from[1]} x2={to[0]} y2={to[1]} />
          {ends.map(([x, y]) => (
            <circle key={x} cx={x} cy={y} r={160} />
          ))}
        </svg>
        <ChevronRight size={26} aria-hidden="true" />
        <svg viewBox="0 0 4000 4000">
          <Pieces round={example} labelled />
        </svg>
      </div>
      <ol>
        <li>
          <h3>{touch ? 'Swipe across the shape' : 'Click one side, then the other'}</h3>
          <p>It cuts in a straight line {touch ? 'when you let go' : 'on the second click'}.</p>
        </li>
        <li>
          <h3>Match the size asked for</h3>
          <p>Every 1% you’re off costs 8 points.</p>
        </li>
      </ol>
      <div className="goals">
        {ROUNDS.map(({ goal, name }, i) => (
          <div key={i}>
            <i
              style={{ background: `linear-gradient(90deg, #23bcb0 ${goal}%, #ff7560 ${goal}%)` }}
            />
            {name}
          </div>
        ))}
      </div>
      <div className="maximum">
        5 shapes <span>×</span> 100 points <span>=</span>
        <b>
          <Star size={16} fill="#ffcf53" color="#a5680d" aria-hidden="true" />
          500 max
        </b>
      </div>
    </div>
  );
}
