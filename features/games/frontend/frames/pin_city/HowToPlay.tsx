import { Star } from 'lucide-react';
import type { PinCityRound } from '../../../api/generated/PinCityRound.js';
import { Map } from './Map.js';
import './guide.css';

// A fixed example, independent of today's cities, drawn on the game's own map.
const example: PinCityRound = {
  city: 'Tulsa',
  state: 'Oklahoma',
  at: [4981, 3634],
  pin: [4320, 3180],
  miles: 244,
  points: 56,
};

export function HowToPlay() {
  // The Games page shows this, on the device the game is played on.
  const touch = matchMedia('(pointer: coarse)').matches;
  return (
    <div className="rounds-guide pin-guide">
      <div
        className="illustration"
        role="img"
        aria-label="A pin on a map, and the city it was meant for"
      >
        <Map view={[3300, 2620, 3000, 1300]} rounds={[example]} />
      </div>
      <ol>
        <li>
          <h3>{touch ? 'Tap' : 'Click'} where you think the city is</h3>
          <p>Drag the pin to move it, then lock it in.</p>
        </li>
        <li>
          <h3>Closer is better</h3>
          <p>Within 25 miles scores 100. Every 5 miles after that costs 1 point.</p>
        </li>
      </ol>
      <div className="maximum">
        5 cities <span>×</span> 100 points <span>=</span>
        <b>
          <Star size={16} fill="#ffcf53" color="#a5680d" aria-hidden="true" />
          500 max
        </b>
      </div>
    </div>
  );
}
