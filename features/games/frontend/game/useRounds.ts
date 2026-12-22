import { useCallback, useEffect, useRef, useState } from 'react';
import type { GameServer } from './index.js';
import { useRollover } from './rollover.js';

type Rounds<Day> = {
  day?: Day;
  /** Whether the latest round still shows, before the next one. */
  revealed?: boolean;
  busy?: boolean;
  failed?: boolean;
  unsent?: boolean;
};

/** A day of rounds the server scores, as it holds what each is scored against until then. */
export function useRounds<Day extends { day: string; number: number; rounds: unknown[] }>(
  server: GameServer,
) {
  const [state, setState] = useState<Rounds<Day>>({});
  const { day } = state;
  const revision = useRef(0);
  const sending = useRef(false);
  const pending = useRef(false);

  // Refreshes can overlap. A submission supersedes older reads and any wake-up
  // during the write waits until we know which turn the server kept.
  const read = useCallback(async () => {
    if (sending.current) {
      pending.current = true;
      return;
    }
    const request = ++revision.current;
    try {
      const saved = await server.read<Day>('today');
      if (request !== revision.current) return;
      setState((before) => {
        const sameDay = before.day?.day === saved.day;
        const count = before.day?.rounds.length ?? 0;
        if (sameDay && count === saved.rounds.length)
          return { ...before, day: saved, failed: false };
        // A lost reply can still have saved the guess. Show that round once.
        return {
          day: saved,
          revealed: sameDay && before.unsent && saved.rounds.length === count + 1,
        };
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

  /** Sends the round's guess to `path`, and shows how it did. */
  async function reveal(path: string, guess: object) {
    if (!day || sending.current) return;
    sending.current = true;
    revision.current++;
    setState({ day, busy: true });
    try {
      const saved = await server.send<Day>(path, {
        day: day.day,
        turn: day.rounds.length,
        ...guess,
      });
      setState({ day: saved, revealed: true });
    } catch {
      // Never silently replay a guess. Keep it on the page until a read proves it advanced.
      setState({ day, unsent: true });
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
    reveal,
    next: () => setState((before) => ({ ...before, revealed: false })),
  };
}
