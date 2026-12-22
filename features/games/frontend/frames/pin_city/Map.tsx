import type { CSSProperties, HTMLAttributes, ReactNode } from 'react';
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
 * The side of a city its name goes on: away from the pin, or where there is only room beside
 * the pin, above or below the line to it.
 */
function side({ at: [x, y], pin }: PinCityRound, [left, , across]: View) {
  const place = (x - left) / across;
  const before = pin[0] > x;
  if (before ? place > 0.24 : place < 0.76) return before ? 'before' : 'after';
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

/** What is under the finger, larger, held above it. */
export function Lens({ spot }: { spot: Spot }) {
  const [reach, { left, top }] = [620, at(spot)];
  // Whole within the map, however near its edge the finger is.
  const style: CSSProperties = { top, left: `clamp(58px, ${left}, 100% - 58px)` };
  return (
    <span className="lens" style={style}>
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
  const turns = rounds.map((_, turn) => turn).filter((turn) => turn !== shown);
  if (rounds[shown]) turns.push(shown);
  return (
    <div className="pin-map" style={{ aspectRatio: across / down }} {...rest}>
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
                {!faded && <b className={side(round, view)}>{round.city}</b>}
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
