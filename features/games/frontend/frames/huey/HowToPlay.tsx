import { Sparkle, Star } from 'lucide-react';
import { Spectrum } from './Spectrum.js';
import { fromHex, hex, marker } from './wheel.js';
import './guide.css';

// A fixed example, independent of today's palette. Use the same wheel and pin as the game.
const guess = '#F6A1C1';
const tint = fromHex(guess, { hue: 0, saturation: 0 })!;
const pin = marker(tint);

function Example() {
  return (
    <div
      className="illustration"
      role="img"
      aria-label="A player picks a pink shade for Spring Pink"
    >
      <Sparkle size={17} fill="currentColor" />
      <div>
        <div className="wheel">
          <Spectrum brightness={tint.brightness} />
          <span
            style={{ left: 50 + 50 * pin.x + '%', top: 50 + 50 * pin.y + '%', background: guess }}
          />
        </div>
        <div
          className="track"
          style={{ background: `linear-gradient(to right, black, #${hex(tint, 100)})` }}
        >
          <span style={{ left: tint.brightness + '%', background: guess }} />
        </div>
      </div>
      <svg
        className="arrow"
        viewBox="0 0 82 44"
        fill="none"
        stroke="currentColor"
        strokeWidth="2.3"
        strokeLinecap="round"
        strokeLinejoin="round"
      >
        <path d="M4 30 Q35 1 74 25" strokeDasharray="3 6" />
        <path d="M70 13l7 14-15 3" />
      </svg>
      <div className="chip">
        <div style={{ background: guess }} />
        Spring Pink
      </div>
      <Sparkle size={14} fill="currentColor" />
    </div>
  );
}

export function HowToPlay() {
  return (
    <div className="rounds-guide huey-guide">
      <Example />
      <ol>
        <li>
          <h3>Match five color names a day</h3>
          <p>
            Pick a shade on the wheel. Drag toward the edge for richer color. Move the slider left
            to darken it.
          </p>
        </li>
        <li>
          <h3>Lock in your guess</h3>
          <p>
            Press <b>Reveal</b> to see the target. The closer your match, the more points you earn.
          </p>
        </li>
      </ol>
      <div className="match">
        <div>
          <span style={{ background: guess }} />
          Your guess
        </div>
        <div>
          <span style={{ background: '#DFBCC9' }} />
          Target
        </div>
        <strong>
          91 <small>/ 100</small>
        </strong>
      </div>
      <div className="maximum">
        5 rounds <span>×</span> 100 points <span>=</span>
        <b>
          <Star size={16} fill="#ffcf53" color="#a5680d" aria-hidden="true" />
          500 max
        </b>
      </div>
    </div>
  );
}
