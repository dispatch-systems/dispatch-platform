import { symbols } from './board.js';
import './guide.css';

export function HowToPlay() {
  return (
    <div className="categories-guide">
      <b>4 groups of 4</b>
      <div className="categories-group" data-level="0">
        <b>Seasons</b>
        <span>Spring · Summer · Fall · Winter</span>
      </div>
      <div className="categories-scale">
        {['Easy', 'Medium', 'Hard', 'Tricky'].map((name, i) => (
          <b key={name} data-level={i}>
            {symbols[i]} {name}
          </b>
        ))}
      </div>
      <dl>
        <div>
          <dt>Perfect game</dt>
          <dd>100 points</dd>
        </div>
        <div>
          <dt>Each mistake</dt>
          <dd>−25 points</dd>
        </div>
        <div>
          <dt>Mistake limit</dt>
          <dd>4</dd>
        </div>
        <div>
          <dt>Each group if you lose</dt>
          <dd>10 points</dd>
        </div>
        <div>
          <dt>Daily reset</dt>
          <dd>Midnight Pacific</dd>
        </div>
      </dl>
    </div>
  );
}
