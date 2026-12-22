import { useMemo, type CSSProperties } from 'react';
import type { SliceRound } from '../../../api/generated/SliceRound.js';
import { cut, lengthOf, roomiest, type Point } from './cut.js';

export const path = (corners: Point[]) => corners.map((p) => p.join()).join(' ');
export const percent = (share: number) => share.toFixed(1) + '%';

/** A shape's two pieces, slid apart along the cut. */
export function Pieces({ round, labelled }: { round: SliceRound; labelled?: boolean }) {
  const { shape, line } = round;
  const pieces = useMemo(
    () =>
      cut(shape, line)?.map(({ corners, share }) => ({
        corners,
        share,
        label: labelled ? roomiest(corners) : undefined,
      })),
    [shape, line, labelled],
  );
  const [a, b] = line;
  // Straight off the cut, which one piece slides along and the other slides against.
  const [x, y] = [(a[1] - b[1]) / lengthOf(line), (b[0] - a[0]) / lengthOf(line)];
  const along = (p: Point) => (p[0] - a[0]) * x + (p[1] - a[1]) * y > 1;
  return pieces?.map(({ corners, share, label }, i) => {
    const by = (corners.some(along) ? 1 : -1) * (labelled ? 90 : 130);
    return (
      <g
        key={i}
        className={i ? 'piece' : 'piece off'}
        style={{ '--x': x * by + 'px', '--y': y * by + 'px' } as CSSProperties}
      >
        <polygon points={path(corners)} />
        {label && (
          <text x={label[0]} y={label[1] + 80}>
            {percent(share)}
          </text>
        )}
      </g>
    );
  });
}
