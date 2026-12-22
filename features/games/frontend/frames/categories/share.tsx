import { Flame } from 'lucide-react';
import type { CategoryScore } from '../../game/calls.js';
import { symbols } from './board.js';
import './share.css';

export function categoryText(result: CategoryScore) {
  const { number, contrast, points, streak, solved, history } = result;
  const marks = contrast ? symbols : ['🟨', '🟩', '🟦', '🟪'];
  const trace = history.map((row) => row.map((i) => marks[i]).join('')).join('\n');
  return `Categories #${number} · ${solved}/4\n\n${trace}\n\n${points} pts · ${streak}-day streak`;
}

export function CategoryCard({ result }: { result: CategoryScore }) {
  return (
    <div className="categories-card" role="img" aria-label={categoryText(result)}>
      <div>
        <strong>
          Categories <small>#{result.number}</small>
        </strong>
        <b>
          {result.points} <small>/ 100</small>
        </b>
        <span>
          <Flame size={16} />
          {result.streak}-day streak
        </span>
      </div>
      <div className="categories-trail">
        {result.history.flat().map((i, index) => (
          <i key={index} data-level={i}>
            {result.contrast ? symbols[i] : ''}
          </i>
        ))}
      </div>
    </div>
  );
}
