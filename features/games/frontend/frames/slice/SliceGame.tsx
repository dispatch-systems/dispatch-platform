import type { Slice } from '../../../api/generated/Slice.js';
import type { GameServer } from '../../game/index.js';
import { Progress } from '../../game/Rounds.js';
import { Board } from './Board.js';
import { ROUNDS, shareOf } from './cut.js';
import { percent } from './Pieces.js';
import { Results } from './Results.js';
import { useSlice } from './useSlice.js';
import './slice.css';

/** The pieces as one bar, with the goal marked on it. */
function Balance({ goal, share }: { goal: number; share?: number }) {
  return (
    <div className="balance">
      <div className="bar" data-cut={share !== undefined}>
        <i style={{ width: (share ?? 0) + '%' }} />
        <b style={{ left: goal + '%' }} />
      </div>
      <div className="reading">
        <span>Goal {Number.isInteger(goal) ? goal + '%' : percent(goal)}</span>
        {share !== undefined && <strong>{percent(Math.abs(share - goal))} off</strong>}
      </div>
    </div>
  );
}

function Day({
  server,
  day,
  state,
}: {
  server: GameServer;
  day: Slice;
  state: ReturnType<typeof useSlice>;
}) {
  const { made, revealed, unsent, slice, retry, next } = state;
  const rounds = made ? [...day.rounds, made] : day.rounds;
  const last = made ?? (revealed ? rounds.at(-1) : undefined);
  if (day.result && !last) return <Results server={server} day={day} result={day.result} />;
  const turn = rounds.length - (last ? 1 : 0);
  const { goal, ask } = ROUNDS[turn]!;
  const shares = rounds.map(shareOf);
  return (
    <div className="round">
      <Progress
        round={turn + 1}
        total={rounds.reduce((sum, round) => sum + round.points, 0)}
        fills={shares.map(
          (share) => `linear-gradient(90deg, #23bcb0 ${share}%, #ff7560 ${share}%)`,
        )}
      />
      <h2>{ask}</h2>
      <Board key={turn} name={ask} shape={day.shape ?? []} round={last} slice={slice} />
      <div className="foot">
        <Balance goal={goal} share={last && shares[turn]} />
        {last && (
          <div className="outcome">
            <p className="score" role="status">
              {last.points} <small>/ 100</small>
            </p>
            {unsent && <p role="alert">Couldn’t save. Try again.</p>}
            <button type="button" className="primary" onClick={unsent ? retry : next}>
              {unsent ? 'Retry' : turn === 4 ? 'View results' : 'Next shape'}
            </button>
          </div>
        )}
      </div>
    </div>
  );
}

export function SliceGame({ server }: { server: GameServer }) {
  const state = useSlice(server);
  return (
    <main className="slice">
      {state.day ? (
        <Day key={state.day.day} server={server} day={state.day} state={state} />
      ) : state.failed ? (
        <button type="button" onClick={() => void state.refresh()}>
          Retry loading
        </button>
      ) : (
        <p role="status">Loading…</p>
      )}
    </main>
  );
}
