import { useCallback, useEffect, useRef, useState } from 'react';
import type { Huey } from '../../../api/generated/Huey.js';
import type { GameServer } from '../../game/index.js';
import { useRollover } from '../../game/rollover.js';

type Palette = {
  day?: Huey;
  revealed?: boolean;
  busy?: boolean;
  failed?: boolean;
  unsent?: boolean;
};

export function usePalette(server: GameServer) {
  const [state, setState] = useState<Palette>({});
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
      const saved = await server.read<Huey>('today');
      if (request !== revision.current) return;
      setState((before) => {
        const sameDay = before.day?.day === saved.day;
        const count = before.day?.rounds.length ?? 0;
        if (sameDay && count === saved.rounds.length)
          return { ...before, day: saved, failed: false };
        // A lost reply can still have saved the guess. Show that comparison once.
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

  async function reveal(hex: string) {
    if (!day || sending.current) return;
    sending.current = true;
    revision.current++;
    setState({ day, busy: true });
    try {
      const saved = await server.send<Huey>('guess', {
        day: day.day,
        turn: day.rounds.length,
        hex,
      });
      setState({ day: saved, revealed: true });
    } catch {
      // Never silently replay a guess. Keep the picker mounted until a read proves it advanced.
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
