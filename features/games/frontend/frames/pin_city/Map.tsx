import { useLayoutEffect, useRef, useState, type HTMLAttributes, type ReactNode } from 'react';
import type { PinCityRound } from '../../../api/generated/PinCityRound.js';
import states from './states.json';
import './map.css';

/** A place on the map, in tenths of the units it is drawn in. */
export type Spot = [x: number, y: number];
/** A part of the map: its left and top, and how far it goes across and down. */
type View = readonly [left: number, top: number, across: number, down: number];
export const WHOLE: View = [80, 40, 9600, 6120];

export const away = (miles: number) => `${miles} ${miles === 1 ? 'mile' : 'miles'} off`;

/**
 * The side of a city its name goes on, on a map this wide: away from the pin, or where there is
 * only room beside the pin, above or below the line to it.
 */
function side({ at: [x, y], pin, city }: PinCityRound, [left, , across]: View, width: number) {
  const place = (width * (x - left)) / across;
  const before = pin[0] > x;
  // Its letters at their widest, with the space around them.
  const name = 33 + 8.5 * city.length;
  if (name < (before ? place : width - place)) return before ? 'before' : 'after';
  return (before ? 'after ' : 'before ') + (pin[1] - y > 900 ? 'above' : 'below');
}

/** Where a spot is in the view, as its elements are placed. */
const at = ([x, y]: Spot, [left, top, across, down] = WHOLE) => ({
  left: (100 * (x - left)) / across + '%',
  top: (100 * (y - top)) / down + '%',
});

function States({ lit }: { lit?: string }) {
  return Object.entries(states).map(([name, d]) => (
    <path key={name} d={d} className={name === lit ? 'state lit' : 'state'} />
  ));
}

export function Pin({ spot, view, faded }: { spot: Spot; view?: View; faded?: boolean }) {
  return (
    <svg className="pin" viewBox="-20 -52 40 54" style={at(spot, view)} data-faded={faded}>
      <path d="M0 0C-5-15-18-23-18-34a18 18 0 0 1 36 0C18-23 5-15 0 0Z" />
      <circle cy={-34} r={7} />
    </svg>
  );
}

/** The lens's middle from the finger, and from the page's edge at its nearest. */
const [HELD, EDGE] = [86, 62];

/** What is under the finger, larger, held above it, or round to its side at the page's top. */
export function Lens({ spot, x, y }: { spot: Spot; x: number; y: number }) {
  const reach = 620;
  const top = Math.max(EDGE, y - HELD);
  const aside = Math.sqrt(Math.max(0, HELD ** 2 - (y - top) ** 2));
  const end = innerWidth - EDGE;
  const left = Math.min(end, Math.max(EDGE, x + (x + aside > end ? -aside : aside)));
  return (
    <span className="lens" style={{ left, top }}>
      <svg viewBox={[spot[0] - reach, spot[1] - reach, 2 * reach, 2 * reach].join(' ')}>
        <States />
      </svg>
      <i />
    </span>
  );
}

/**
 * The map, with the rounds played on it: the one `shown` over the others, its city named and
 * its state lit. Pins and names keep their size however large the map is.
 */
export function Map({
  view = WHOLE,
  rounds = [],
  shown = 0,
  children,
  ...rest
}: {
  view?: View;
  rounds?: PinCityRound[];
  shown?: number;
  children?: ReactNode;
} & HTMLAttributes<HTMLDivElement>) {
  const [, , across, down] = view;
  const root = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(0);
  useLayoutEffect(() => {
    const observer = new ResizeObserver(([entry]) => setWidth(entry!.contentRect.width));
    observer.observe(root.current!);
    return () => observer.disconnect();
  }, []);
  const turns = rounds.map((_, turn) => turn).filter((turn) => turn !== shown);
  if (rounds[shown]) turns.push(shown);
  return (
    <div ref={root} className="pin-map" style={{ aspectRatio: across / down }} {...rest}>
      <svg viewBox={view.join(' ')}>
        <States lit={rounds[shown]?.state} />
        {turns.map((turn) => {
          const { pin, at: city } = rounds[turn]!;
          return (
            <line
              key={turn}
              data-faded={turn !== shown}
              x1={pin[0]}
              y1={pin[1]}
              x2={city[0]}
              y2={city[1]}
            />
          );
        })}
      </svg>
      <div className="played">
        {turns.map((turn) => {
          const [round, faded] = [rounds[turn]!, turn !== shown];
          return (
            <div key={turn}>
              <span className="city" style={at(round.at, view)} data-faded={faded}>
                {!faded && <b className={side(round, view, width)}>{round.city}</b>}
              </span>
              <Pin spot={round.pin} view={view} faded={faded} />
            </div>
          );
        })}
      </div>
      {children}
    </div>
  );
}
