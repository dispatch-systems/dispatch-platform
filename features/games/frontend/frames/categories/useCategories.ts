import { useCallback, useEffect, useRef, useState } from 'react';
import type { Categories } from '../../../api/generated/Categories.js';
import { GameRefused, type GameServer } from '../../game/index.js';
import { useRollover } from '../../game/rollover.js';
import { useReveal } from './useReveal.js';
import { shuffled } from './board.js';

export function useCategories(server: GameServer) {
  const [board, setBoard] = useState<Categories>();
  const { grid, reveal } = useReveal(board);
  const [order, setOrder] = useState<number[]>([]);
  const [selected, select] = useState<number[]>([]);
  const [message, setMessage] = useState('');
  const [failed, setFailed] = useState(false);
  const [sending, setSending] = useState(false);
  const current = useRef<Categories>(undefined);
  const revision = useRef(0);
  const guessing = useRef(false);
  const queued = useRef(false);
  // Keep the submitted tiles through a failed POST and any failed recovery reads.
  const submitted = useRef<number[]>(undefined);

  // Reads can overlap. A turn supersedes older ones, and a wake-up while it is sent waits until
  // the server has answered it. A lost reply is resolved by reading, never by replaying a guess.
  const request = useCallback(
    async function load(tiles?: number[]) {
      if (guessing.current) {
        if (!tiles) queued.current = true;
        return;
      }
      const latest = ++revision.current;
      const before = current.current;
      if (tiles) {
        guessing.current = true;
        setSending(true);
      }
      try {
        let next: Categories;
        if (before && tiles) {
          submitted.current = tiles;
          try {
            next = await server.send<Categories>('guess', {
              day: before.day,
              turn: before.turn,
              tiles,
            });
          } catch (error) {
            if (error instanceof GameRefused && error.code === 'already_tried') {
              submitted.current = undefined;
              setMessage('Already guessed');
              return;
            }
            next = await server.read<Categories>('today');
            if (next.day === before.day && next.turn === before.turn) setMessage('Guess not saved');
          }
        } else next = await server.read<Categories>('today');
        if (latest !== revision.current) return;
        if (before?.day !== next.day) {
          server.puzzle(next.number);
          setOrder(next.tiles.map((_, i) => i));
        }
        if (before?.day !== next.day || before.turn !== next.turn) {
          const guess = submitted.current;
          if (before && tiles) await reveal(before, next, tiles);
          const missed =
            guess &&
            before?.day === next.day &&
            next.turn === before.turn + 1 &&
            next.mistakes > before.mistakes &&
            next.lastGuess?.every((tile) => guess.includes(tile));
          if (!missed) select([]);
          setMessage(missed ? (next.oneAway ? 'One away!' : 'Try again') : '');
        }
        submitted.current = undefined;
        current.current = next;
        setBoard(next);
        setFailed(false);
      } catch {
        if (latest === revision.current) setFailed(true);
      } finally {
        if (tiles) {
          guessing.current = false;
          setSending(false);
        }
        if (!guessing.current && queued.current) {
          queued.current = false;
          void load();
        }
      }
    },
    [server, reveal],
  );
  const refresh = useCallback(() => {
    if (!document.hidden) void request();
  }, [request]);
  useRollover(refresh, board?.day);
  useEffect(() => {
    void request();
    document.addEventListener('visibilitychange', refresh);
    window.addEventListener('online', refresh);
    return () => {
      document.removeEventListener('visibilitychange', refresh);
      window.removeEventListener('online', refresh);
    };
  }, [refresh, request]);

  function toggle(i: number) {
    if (sending) return;
    submitted.current = undefined;
    if (selected.includes(i)) select(selected.filter((t) => t !== i));
    else if (selected.length < 4) select([...selected, i]);
    else {
      setMessage('4 selected');
      return;
    }
    setMessage('');
  }
  return {
    board,
    grid,
    order,
    selected,
    toggle,
    message,
    failed,
    refresh,
    sending,
    clear: () => {
      submitted.current = undefined;
      select([]);
      setMessage('');
    },
    shuffle: () => {
      setOrder(shuffled(order));
      setMessage('');
    },
    submit: () => {
      if (selected.length === 4 && !sending && !failed) void request(selected);
    },
  };
}
