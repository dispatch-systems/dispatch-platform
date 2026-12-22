import { useCallback, useEffect, useRef, useState } from 'react';
import type { Slice } from '../../../api/generated/Slice.js';
import type { SliceRound } from '../../../api/generated/SliceRound.js';
import type { GameServer } from '../../game/index.js';
import { useRollover } from '../../game/rollover.js';
import { cut, ROUNDS, score, type Line } from './cut.js';

type Play = {
  day?: Slice;
  /** The cut on its way to the server, scored here until its answer comes. */
  made?: SliceRound;
  /** Whether the latest cut still shows, before the next shape. */
  revealed?: boolean;
  failed?: boolean;
  unsent?: boolean;
};

export function useSlice(server: GameServer) {
  const [state, setState] = useState<Play>({});
  const { day, made } = state;
  const revision = useRef(0);
  const sending = useRef(false);
  const pending = useRef(false);

  // Reads can overlap. A cut supersedes older ones, and a wake-up while it is sent waits
  // until the server has answered which turn it kept.
  const read = useCallback(async () => {
    if (sending.current) {
      pending.current = true;
      return;
    }
    const request = ++revision.current;
    try {
      const saved = await server.read<Slice>('today');
      if (request !== revision.current) return;
      setState((before) => {
        const sameDay = before.day?.day === saved.day;
        const count = before.day?.rounds.length ?? 0;
        if (sameDay && count === saved.rounds.length)
          return { ...before, day: saved, failed: false };
        // A lost reply can still have saved the cut. Show the one the server kept, unless
        // it is this one and they have already gone on from it.
        const kept = sameDay && before.unsent && saved.rounds.length === count + 1;
        const same = String(saved.rounds.at(-1)?.line) === String(before.made?.line);
        return { day: saved, revealed: kept && (before.revealed || !same) };
      });
    } catch {
      if (request === revision.current) setState((before) => ({ ...before, failed: true }));
    }
  }, [server]);
  const refresh = useCallback(() => void read(), [read]);
  useRollover(refresh, day?.day);
  useEffect(() => {
    const wake = () => {
      if (!document.hidden) refresh();
    };
    refresh();
    document.addEventListener('visibilitychange', wake);
    window.addEventListener('online', wake);
    return () => {
      document.removeEventListener('visibilitychange', wake);
      window.removeEventListener('online', wake);
    };
  }, [refresh]);
  const number = day?.number;
  useEffect(() => {
    if (number) server.puzzle(number);
  }, [number, server]);

  async function send(round: SliceRound) {
    if (!day || sending.current) return;
    sending.current = true;
    revision.current++;
    setState({ day, made: round, revealed: true });
    try {
      const saved = await server.send<Slice>('cut', {
        day: day.day,
        turn: day.rounds.length,
        line: round.line,
      });
      // They may have gone on to the next shape before the answer came with it.
      setState(({ revealed }) => ({ day: saved, revealed }));
    } catch {
      // Keep the cut to send again, unless a read shows that the server has it.
      setState((before) => ({ ...before, unsent: true }));
      pending.current = true;
    } finally {
      sending.current = false;
      if (pending.current) {
        pending.current = false;
        refresh();
      }
    }
  }

  return {
    ...state,
    refresh,
    /** Cuts the shape along the line. One that misses it costs nothing. */
    slice: (line: Line) => {
      const pieces = day?.shape && cut(day.shape, line);
      if (!pieces) return;
      const points = score(pieces[0].share, ROUNDS[day.rounds.length]!.goal);
      void send({ shape: day.shape!, line, points });
    },
    retry: () => made && void send(made),
    next: () => setState((before) => ({ ...before, revealed: false })),
  };
}
