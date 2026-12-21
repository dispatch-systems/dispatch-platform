import { useCallback, useEffect, useRef, useState } from 'react';
import type { Categories } from '../../../api/generated/Categories.js';
import { GameRefused, type GameServer } from '../../game/index.js';
import { useRollover } from '../../game/rollover.js';
import { shuffled } from './board.js';

export function useCategories(server: GameServer) {
  const [board, setBoard] = useState<Categories>();
  const [order, setOrder] = useState<number[]>([]);
  const [selected, select] = useState<number[]>([]);
  const [message, setMessage] = useState('');
  const [failed, setFailed] = useState(false);
  const [sending, setSending] = useState(false);
  const [reading, setReading] = useState(false);
  const current = useRef<Categories>(undefined);
  const pending = useRef(false);
  const queued = useRef(false);

  // Serialize reads and turns. A lost reply is resolved by reading, never by replaying a guess.
  const request = useCallback(
    async function load(tiles?: number[]) {
      if (pending.current) {
        if (!tiles) queued.current = true;
        return;
      }
      pending.current = true;
      const before = current.current;
      if (tiles) setSending(true);
      else setReading(true);
      try {
        let next: Categories;
        let accepted = false;
        if (before && tiles) {
          try {
            next = await server.send<Categories>('guess', {
              day: before.day,
              turn: before.turn,
              tiles,
            });
            accepted = true;
          } catch (error) {
            if (error instanceof GameRefused && error.code === 'already_tried') {
              setMessage('Already guessed');
              return;
            }
            next = await server.read<Categories>('today');
            if (next.day === before.day && next.turn === before.turn) setMessage('Guess not saved');
          }
        } else next = await server.read<Categories>('today');
        if (before?.day !== next.day) {
          server.puzzle(next.number);
          setOrder(next.tiles.map((_, i) => i));
        }
        if (before?.day !== next.day || before.turn !== next.turn) {
          const missed = accepted && before && next.mistakes > before.mistakes;
          if (!missed) select([]);
          setMessage(missed ? (next.oneAway ? 'One away!' : 'Try again') : '');
        }
        current.current = next;
        setBoard(next);
        setFailed(false);
      } catch {
        setFailed(true);
      } finally {
        pending.current = false;
        setSending(false);
        setReading(false);
        if (queued.current) {
          queued.current = false;
          void load();
        }
      }
    },
    [server],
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
    order,
    selected,
    toggle,
    message,
    failed,
    refresh,
    sending,
    reading,
    clear: () => {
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
