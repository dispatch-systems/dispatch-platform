import { useEffect, useRef, useState, type PointerEvent } from 'react';
import type { SliceRound } from '../../../api/generated/SliceRound.js';
import { across, lengthOf, type Line, type Point } from './cut.js';
import { path, Pieces } from './Pieces.js';

/** Any shorter is a tap, or a click whose mouse slipped, and no cut. */
const SHORT = 300;

/**
 * The shape, and the line being drawn over it. A finger swipes and lets go. A mouse clicks
 * where the cut starts and then where it ends, or drags as a finger does.
 */
export function Board({
  name,
  shape,
  round,
  slice,
}: {
  name: string;
  shape: Point[];
  /** The cut made, once there is one. */
  round?: SliceRound;
  slice: (line: Line) => void;
}) {
  const svg = useRef<SVGSVGElement>(null);
  // From where the cut starts to where the pointer is, and whether that is a mouse.
  const [drawing, setDrawing] = useState<{ line: Line; mouse: boolean }>();
  // The pointer held down, none between a mouse's two clicks.
  const held = useRef<number>(undefined);
  const drop = () => {
    held.current = undefined;
    setDrawing(undefined);
  };
  useEffect(() => {
    const escape = (event: KeyboardEvent) => {
      if (event.key === 'Escape') drop();
    };
    addEventListener('keydown', escape);
    return () => removeEventListener('keydown', escape);
  }, []);
  const at = (event: PointerEvent): Point => {
    const matrix = svg.current!.getScreenCTM()!.inverse();
    const { x, y } = new DOMPoint(event.clientX, event.clientY).matrixTransform(matrix);
    return [x, y];
  };
  function finish(drawn: Line) {
    drop();
    slice(across(drawn));
  }
  function down(event: PointerEvent) {
    if (round || event.button || held.current !== undefined) return;
    const point = at(event);
    const mouse = event.pointerType === 'mouse';
    if (drawing && mouse) {
      // The second click cuts. One back on the start takes the start away.
      const line: Line = [drawing.line[0], point];
      if (lengthOf(line) > SHORT) finish(line);
      else drop();
      return;
    }
    svg.current!.setPointerCapture(event.pointerId);
    held.current = event.pointerId;
    setDrawing({ line: [point, point], mouse });
  }
  function move(event: PointerEvent) {
    if (drawing && (held.current ?? event.pointerId) === event.pointerId)
      setDrawing({ ...drawing, line: [drawing.line[0], at(event)] });
  }
  function up(event: PointerEvent) {
    if (!drawing || held.current !== event.pointerId) return;
    held.current = undefined;
    const line: Line = [drawing.line[0], at(event)];
    if (lengthOf(line) > SHORT) finish(line);
    else if (!drawing.mouse) drop();
  }
  const start = drawing?.mouse ? drawing.line[0] : undefined;
  const drawn = drawing && lengthOf(drawing.line) > SHORT ? across(drawing.line) : undefined;
  return (
    <svg
      ref={svg}
      className="board"
      viewBox="0 0 4000 4000"
      role="img"
      aria-label={name}
      data-cut={!!round}
      onPointerDown={down}
      onPointerMove={move}
      onPointerUp={up}
      onPointerCancel={(event) => {
        if (held.current === event.pointerId) drop();
      }}
    >
      {round ? (
        <Pieces round={round} labelled />
      ) : (
        <>
          <polygon className="whole" points={path(shape)} />
          {drawn && <line x1={drawn[0][0]} y1={drawn[0][1]} x2={drawn[1][0]} y2={drawn[1][1]} />}
          {start && <circle cx={start[0]} cy={start[1]} r={90} />}
        </>
      )}
    </svg>
  );
}
