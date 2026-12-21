import { useCallback, useEffect, useRef, useState } from 'react';
import { localDate } from '../../../../../core/shell/frontend/lib/day.js';
import type { Vault } from '../../../api/generated/Vault.js';
import { GameRefused, type GameServer } from '../../game/index.js';
import { blank, clear, draft, remember, type Draft } from './draft.js';

export type Panel = 'picker' | 'offer' | 'history' | 'revealed' | 'result' | 'known' | 'roll';
type Move = 'guess' | 'hint';

export function useVault(server: GameServer) {
  const [board, setBoard] = useState<Vault>();
  const [input, setInput] = useState<Draft>({ code: blank, notes: clear });
  const [panel, setPanel] = useState<Panel>();
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const pending = useRef(false);
  const current = useRef<Vault>(undefined);
  const [retry, setRetry] = useState<Move | 'load'>();
  const request = useCallback(
    async (move?: Move) => {
      if (pending.current) return;
      const before = current.current;
      pending.current = true;
      setBusy(true);
      setError('');
      setRetry(undefined);
      try {
        let next: Vault;
        if (move && before) {
          try {
            next = await server.send<Vault>(move, {
              day: before.day,
              turn: before.guesses.length + before.hints.length,
              ...(move === 'guess' ? { code: input.code } : {}),
            });
          } catch (e) {
            if (!(e instanceof GameRefused)) throw e;
            if (e.code === 'one_code') {
              setPanel('known');
              return;
            }
            if (e.code !== 'vault_moved') throw e;
            next = await server.read<Vault>('today');
          }
        } else next = await server.read<Vault>('today');
        current.current = next;
        setBoard(next);
        server.show(next.number);
        const rolled = before && before.day !== next.day;
        const advanced =
          !before ||
          rolled ||
          before.guesses.length !== next.guesses.length ||
          before.hints.length !== next.hints.length;
        if (advanced) {
          setInput(draft(next));
          if (next.answer) remember(next, { code: blank, notes: '' });
          setPanel(
            rolled
              ? 'roll'
              : next.answer && before
                ? 'result'
                : move === 'hint' && before && next.hints.length > before.hints.length
                  ? 'revealed'
                  : undefined,
          );
        }
      } catch {
        setPanel(undefined);
        setError(move ? 'Couldn’t confirm that turn.' : 'Couldn’t load Vault.');
        setRetry(move ?? 'load');
      } finally {
        pending.current = false;
        setBusy(false);
      }
    },
    [input.code, server],
  );

  // Recheck at Pacific midnight, on returning to the page, and after reconnecting.
  // A background read never races a write or clears a draft on an unchanged board.
  const read = useRef(request);
  useEffect(() => {
    read.current = request;
  }, [request]);
  useEffect(() => {
    const refresh = () => {
      if (!document.hidden) void read.current();
    };
    let date = localDate('America/Los_Angeles');
    const hour = 3600000;
    let timer: ReturnType<typeof setTimeout>;
    function check() {
      const now = localDate('America/Los_Angeles');
      if (now !== date) {
        date = now;
        refresh();
      }
      timer = setTimeout(check, hour - (Date.now() % hour));
    }
    void read.current();
    check();
    document.addEventListener('visibilitychange', refresh);
    window.addEventListener('online', refresh);
    return () => {
      clearTimeout(timer);
      document.removeEventListener('visibilitychange', refresh);
      window.removeEventListener('online', refresh);
    };
  }, []);
  function edit(change: Partial<Draft>) {
    if (!board || pending.current || board.answer) return;
    const next = { ...input, ...change };
    remember(board, next);
    setInput(next);
    if (change.code !== undefined) {
      setError('');
      setRetry(undefined);
    }
  }
  function unlock() {
    if (!board || pending.current || board.answer) return;
    setRetry(undefined);
    if (new Set(input.code).size !== 4) {
      setError('Use four different digits');
      return;
    }
    if (board.guesses.some((g) => g.code === input.code)) {
      setError('Already tried');
      return;
    }
    void request('guess');
  }
  return {
    board,
    input,
    edit,
    unlock,
    panel,
    setPanel,
    busy,
    error,
    again: retry ? () => void request(retry === 'load' ? undefined : retry) : undefined,
    hint: () => void request('hint'),
  };
}
