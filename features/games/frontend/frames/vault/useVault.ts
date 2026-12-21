import { useCallback, useEffect, useRef, useState } from 'react';
import { useRollover } from '../../game/rollover.js';
import type { Vault } from '../../../api/generated/Vault.js';
import { GameRefused, type GameServer } from '../../game/index.js';
import { blank, draft, remember } from './draft.js';

export type Panel = 'offer' | 'history' | 'revealed' | 'known' | 'roll';
type Move = 'guess' | 'hint';

export function useVault(server: GameServer) {
  const [board, setBoard] = useState<Vault>();
  const [code, setCode] = useState(blank);
  const [selected, select] = useState<number>();
  const [panel, setPanel] = useState<Panel>();
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const pending = useRef(false);
  const current = useRef<Vault>(undefined);
  const queued = useRef(false);
  const [retry, setRetry] = useState<Move | 'load'>();
  const request = useCallback(
    async (move?: Move) => {
      if (pending.current) {
        if (!move) queued.current = true;
        return;
      }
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
              ...(move === 'guess' ? { code } : {}),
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
        if (before?.number !== next.number) server.puzzle(next.number);
        const rolled = before && before.day !== next.day;
        const newAttempt = !before || rolled || before.guesses.length !== next.guesses.length;
        // A hint is still the same attempt. Another tab may have saved different digits.
        if (newAttempt) {
          setCode(draft(next));
          select(undefined);
          if (next.answer) remember(next, blank);
        }
        if (newAttempt || before.hints.length !== next.hints.length) {
          const revealed = move === 'hint' && before && next.hints.length > before.hints.length;
          setPanel(
            rolled ? (before.answer ? undefined : 'roll') : revealed ? 'revealed' : undefined,
          );
        }
      } catch {
        setPanel(undefined);
        setError(move ? 'Couldn’t confirm that turn.' : 'Couldn’t load Vault.');
        setRetry(move ?? 'load');
      } finally {
        pending.current = false;
        setBusy(false);
        if (queued.current) {
          queued.current = false;
          void read.current();
        }
      }
    },
    [code, server],
  );

  // Recheck at Pacific midnight, on returning to the page, and after reconnecting.
  // A background read never races a write or clears a draft on an unchanged board.
  const read = useRef(request);
  useEffect(() => {
    read.current = request;
  }, [request]);
  const refresh = useCallback(() => {
    if (!document.hidden) void read.current();
  }, []);
  useRollover(refresh, board?.day);
  useEffect(() => {
    void read.current();
    document.addEventListener('visibilitychange', refresh);
    window.addEventListener('online', refresh);
    return () => {
      document.removeEventListener('visibilitychange', refresh);
      window.removeEventListener('online', refresh);
    };
  }, [refresh]);

  useEffect(() => {
    if (!board?.answer) return;
    window.addEventListener('focus', refresh);
    return () => window.removeEventListener('focus', refresh);
  }, [board?.answer, refresh]);

  const cursor = selected ?? code.indexOf('-');
  function edit(at: number, digit: string) {
    if (!board || pending.current || board.answer || at < 0) return;
    const next = code.slice(0, at) + digit + code.slice(at + 1);
    remember(board, next);
    setCode(next);
    select(undefined);
    setError('');
    setRetry(undefined);
  }
  function erase() {
    const last = code.search(/[0-9](?=-*$)/);
    edit(selected !== undefined && code[selected] !== '-' ? selected : last, '-');
  }
  function unlock() {
    if (!board || pending.current || board.answer) return;
    setRetry(undefined);
    if (code.includes('-')) {
      select(undefined);
      setError('Enter four digits');
      return;
    }
    if (new Set(code).size !== 4) {
      setError('Use four different digits');
      return;
    }
    if (board.guesses.some((g) => g.code === code)) {
      setError('Already tried');
      return;
    }
    void request('guess');
  }
  return {
    board,
    code,
    cursor,
    select,
    enter: (digit: string) => edit(cursor, digit),
    erase,
    unlock,
    panel,
    setPanel,
    busy,
    error,
    again: retry ? () => void request(retry === 'load' ? undefined : retry) : undefined,
    hint: () => void request('hint'),
  };
}
