import { Check, Flag, Star } from 'lucide-react';
import { useState } from 'react';
import type { Huey } from '../../../api/generated/Huey.js';
import type { HueyRound } from '../../../api/generated/HueyRound.js';
import { type GameServer, startGame } from '../../game/index.js';
import { Picker } from './Picker.js';
import { Results } from './Results.js';
import { usePalette } from './usePalette.js';
import './huey.css';

const reportLabels = {
  ready: 'Report color',
  saving: 'Reporting…',
  sent: 'Reported',
  failed: 'Retry report',
};

function Comparison({ round, last, next }: { round: HueyRound; last: boolean; next: () => void }) {
  return (
    <>
      <h2>{round.name}</h2>
      <div className="pair">
        {[round.guess, round.target].map((hex, i) => (
          <div key={i}>
            <div className="sample" style={{ backgroundColor: '#' + hex }} />
            <b>{i ? 'Target' : 'Your guess'}</b>
            <code>#{hex}</code>
          </div>
        ))}
      </div>
      <p className="score" role="status">
        {round.points} <small>/ 100</small>
      </p>
      <button type="button" className="primary" onClick={next}>
        {last ? 'View results' : 'Next color'}
      </button>
    </>
  );
}

function Palette({
  server,
  day,
  state,
}: {
  server: GameServer;
  day: Huey;
  state: ReturnType<typeof usePalette>;
}) {
  const { rounds, name, result } = day;
  const { revealed, reveal, busy, failed, unsent, refresh, next } = state;
  const [reports, setReports] = useState<Record<number, keyof typeof reportLabels>>({});
  function reportButton(turn: number) {
    const flag = rounds[turn]?.reported ? 'sent' : (reports[turn] ?? 'ready');
    const Icon = flag === 'sent' ? Check : Flag;
    async function send() {
      setReports((before) => ({ ...before, [turn]: 'saving' }));
      try {
        await server.send('report', { day: day.day, turn });
        setReports((before) => ({ ...before, [turn]: 'sent' }));
      } catch {
        setReports((before) => ({ ...before, [turn]: 'failed' }));
      }
    }
    return (
      <button
        type="button"
        className="report"
        aria-live="polite"
        disabled={flag === 'saving' || flag === 'sent'}
        onClick={() => void send()}
      >
        <Icon size={15} aria-hidden="true" />
        {reportLabels[flag]}
      </button>
    );
  }
  const last = revealed ? rounds.at(-1) : undefined;
  const number = rounds.length + (last ? 0 : 1);
  const total = rounds.reduce((sum, r) => sum + r.points, 0);
  return (
    <>
      {result && !last ? (
        <Results
          day={day}
          result={result}
          server={server}
          total={total}
          reportButton={reportButton}
        />
      ) : (
        <div className="board">
          <div className="progress">
            <div>
              Round {number} <span>/ 5</span>
            </div>
            <div className="steps" aria-hidden="true">
              {Array.from({ length: 5 }, (_, i) => (
                <i
                  key={i}
                  className={i === number - 1 ? 'current' : ''}
                  style={{ backgroundColor: rounds[i] ? '#' + rounds[i].target : undefined }}
                />
              ))}
            </div>
            <div className="points">
              <Star size={17} aria-hidden="true" />
              {total} <span>pts</span>
            </div>
          </div>
          {last ? (
            <div className="comparison">
              <Comparison round={last} last={!name} next={next} />
              {reportButton(rounds.length - 1)}
            </div>
          ) : (
            name && <Picker key={number} name={name} busy={!!busy} reveal={reveal} />
          )}
        </div>
      )}
      {failed ? (
        <div role="alert">
          <button type="button" onClick={() => void refresh()}>
            Retry loading
          </button>
        </div>
      ) : (
        unsent && <p role="alert">Couldn’t save. Try again.</p>
      )}
    </>
  );
}
function HueyGame({ server }: { server: GameServer }) {
  const state = usePalette(server);
  return (
    <main className="huey">
      <div className="content">
        {state.day ? (
          <Palette key={state.day.day} server={server} day={state.day} state={state} />
        ) : state.failed ? (
          <button type="button" onClick={() => void state.refresh()}>
            Retry loading
          </button>
        ) : (
          <p role="status">Loading…</p>
        )}
      </div>
    </main>
  );
}
startGame((server) => <HueyGame server={server} />);
