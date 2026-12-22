import { useState, type PointerEvent } from 'react';
import type { PinCity } from '../../../api/generated/PinCity.js';
import type { GameServer } from '../../game/index.js';
import { Progress } from '../../game/Rounds.js';
import { useRounds } from '../../game/useRounds.js';
import { away, Lens, Map, Pin, WHOLE, type Spot } from './Map.js';
import { Results } from './Results.js';
import './pin-city.css';

type State = ReturnType<typeof useRounds<PinCity>>;

/** Where on the map the pointer is, or the nearest edge when it is beyond it. */
function spotAt({ currentTarget, clientX, clientY }: PointerEvent): Spot {
  const box = currentTarget.getBoundingClientRect();
  const [left, top, across, down] = WHOLE;
  const along = (part: number) => Math.min(1, Math.max(0, part));
  return [
    Math.round(left + across * along((clientX - box.left) / box.width)),
    Math.round(top + down * along((clientY - box.top) / box.height)),
  ];
}

/** A city to find: a click or a tap puts the pin there, and a drag moves it. */
function Round({ day: { rounds, ask }, state }: { day: PinCity; state: State }) {
  const { revealed, busy, unsent, reveal, next } = state;
  const [pin, setPin] = useState<Spot>();
  // The pointer moving the pin, and where on the page it is.
  const [held, setHeld] = useState<{ pointer: number; touch: boolean; x: number; y: number }>();
  const last = revealed ? rounds.at(-1) : undefined;
  const question = `Where’s ${ask}?`;
  function hold(event: PointerEvent) {
    const { pointerId: pointer, pointerType, clientX: x, clientY: y } = event;
    setHeld({ pointer, touch: pointerType === 'touch', x, y });
    setPin(spotAt(event));
  }
  function drop({ pointerId }: PointerEvent) {
    if (held?.pointer === pointerId) setHeld(undefined);
  }
  return (
    <div className="round" data-locked={!!last}>
      <Progress
        round={rounds.length + (last ? 0 : 1)}
        total={rounds.reduce((sum, { points }) => sum + points, 0)}
        fills={rounds.map(
          ({ points }) => `linear-gradient(90deg, #1f9d6f ${points}%, var(--muted) ${points}%)`,
        )}
      />
      <h2>{last ? `${last.city}, ${last.state}` : question}</h2>
      <Map
        role="img"
        aria-label={last ? `${last.city}, ${last.state}` : question}
        rounds={last && [last]}
        onPointerDown={(event) => {
          if (last || busy || held || event.button) return;
          event.currentTarget.setPointerCapture(event.pointerId);
          hold(event);
        }}
        onPointerMove={(event) => {
          if (held?.pointer === event.pointerId) hold(event);
        }}
        onPointerUp={drop}
        onPointerCancel={drop}
      >
        {!last &&
          pin &&
          (held?.touch ? (
            // A finger hides what is under it.
            <Lens spot={pin} x={held.x} y={held.y} />
          ) : (
            <Pin key={held ? 'held' : 'set'} spot={pin} />
          ))}
      </Map>
      <div className="foot">
        {last ? (
          <>
            <p className="score" role="status">
              {last.points} <small>/ 100</small>
            </p>
            <p className="miles">{away(last.miles)}</p>
            <button type="button" className="primary" onClick={next}>
              {ask ? 'Next city' : 'View results'}
            </button>
          </>
        ) : (
          <>
            {unsent && <p role="alert">Couldn’t save. Try again.</p>}
            <button
              type="button"
              className="primary"
              disabled={!pin}
              onClick={() => void reveal('pin', { pin })}
            >
              {unsent ? 'Retry' : 'Lock in'}
            </button>
          </>
        )}
      </div>
    </div>
  );
}

function Day({ server, day, state }: { server: GameServer; day: PinCity; state: State }) {
  const { rounds, result } = day;
  if (result && !state.revealed) return <Results server={server} day={day} result={result} />;
  // One turn's map stays as its city is shown on it.
  return <Round key={rounds.length - (state.revealed ? 1 : 0)} day={day} state={state} />;
}

export function PinCityGame({ server }: { server: GameServer }) {
  const state = useRounds<PinCity>(server);
  return (
    <main className="pin-city">
      {state.day ? (
        <Day key={state.day.day} server={server} day={state.day} state={state} />
      ) : state.failed ? (
        <button type="button" onClick={state.refresh}>
          Retry loading
        </button>
      ) : (
        <p role="status">Loading…</p>
      )}
    </main>
  );
}
