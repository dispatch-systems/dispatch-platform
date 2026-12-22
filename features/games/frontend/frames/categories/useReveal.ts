import { useCallback, useLayoutEffect, useRef } from 'react';
import type { Categories } from '../../../api/generated/Categories.js';

const motion = () =>
  !document.hidden && matchMedia('(prefers-reduced-motion: no-preference)').matches;
const ease = 'cubic-bezier(.2,.75,.25,1)';

// Move the existing buttons into the next open row while the submission still
// owns the board. Preserve the visual order within both sets, even after a shuffle.
async function gather(grid: HTMLElement, tiles: number[]) {
  const buttons = Array.from(grid.querySelectorAll('button'));
  const positions = buttons.map(({ offsetLeft, offsetTop }) => ({
    left: offsetLeft,
    top: offsetTop,
  }));
  let picked = 0;
  let other = 4;
  const moves = buttons.map((button, i) => {
    const solved = tiles.includes(Number(button.dataset.tile));
    const from = positions[i]!;
    const to = positions[solved ? picked++ : other++]!;
    const move = `translate(${to.left - from.left}px, ${to.top - from.top}px)`;
    return button.animate(
      [{ transform: solved ? 'translateY(-6px) scale(1.025)' : 'none' }, { transform: move }],
      { duration: 320, easing: 'ease-in-out', fill: 'forwards' },
    );
  });
  // Background tabs can suspend animations. A saved turn must still settle.
  const finish = () => moves.forEach((animation) => animation.finish());
  document.addEventListener('visibilitychange', finish);
  try {
    await Promise.allSettled(moves.map((animation) => animation.finished));
  } finally {
    document.removeEventListener('visibilitychange', finish);
  }
  return moves;
}

export function useReveal(board?: Categories) {
  const grid = useRef<HTMLDivElement>(null);
  const first = useRef<number>(undefined);
  const moves = useRef<Animation[]>([]);
  const reveal = useCallback(async (before: Categories, next: Categories, guess: number[]) => {
    const group = next.groups[before.groups.length];
    const element = grid.current;
    if (!element || !group || !motion() || before.day !== next.day || !element.animate) return;
    if (group.solved) {
      if (!group.tiles.every((tile) => guess.includes(tile))) return;
      moves.current = await gather(element, guess);
    } else if (!next.lastGuess?.every((tile) => guess.includes(tile))) return;
    first.current = before.groups.length;
  }, []);

  useLayoutEffect(() => {
    // Keep the last frame until React has placed the remaining tiles in their new cells.
    moves.current.forEach((move) => move.cancel());
    moves.current = [];
    const start = first.current;
    first.current = undefined;
    const element = grid.current;
    if (!element || start === undefined || !board || !motion()) return;
    const rows = Array.from(element.querySelectorAll<HTMLElement>('.categories-group'));
    rows.slice(start).forEach((row, i) => {
      const delay = i * 235;
      row.animate(
        [
          { transform: 'scale(.94)', opacity: 0 },
          { transform: 'scale(1)', opacity: 1 },
        ],
        { duration: 260, delay, easing: ease, fill: 'backwards' },
      );
      row.querySelector('b')?.animate(
        [
          { transform: 'translateY(6px)', opacity: 0 },
          { transform: 'none', opacity: 1 },
        ],
        { duration: 210, delay: delay + 100, easing: ease, fill: 'backwards' },
      );
    });
    if (board.result?.points === 100) {
      element.parentElement
        ?.querySelector('h2 svg')
        ?.animate(
          [
            { transform: 'scale(1)' },
            { transform: 'rotate(-16deg) scale(1.5)' },
            { transform: 'scale(1)' },
          ],
          { duration: 470, delay: 520, easing: 'ease-out' },
        );
      rows.forEach((row, i) => {
        row.animate(
          [{ transform: 'none' }, { transform: 'translateY(-6px)' }, { transform: 'none' }],
          { duration: 350, delay: 560 + 65 * i, easing: 'ease-in-out' },
        );
      });
    }
  }, [board]);
  return { grid, reveal };
}
