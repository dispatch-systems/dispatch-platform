import { useCallback, useEffect, useRef, useState } from 'react';
import type { Wordy } from '../../../api/generated/Wordy.js';
import { GameRefused, type GameServer } from '../../game/index.js';
import { LETTERS, typing } from './board.js';
import { useRollover } from '../../game/rollover.js';

type Board = {
  day?: Wordy;
  typed: string;
  fresh?: number;
  invalid?: boolean;
  failed?: boolean;
  unsent?: boolean;
  rejected?: number;
};

const sameTurn = (before: Wordy | undefined, now: Wordy) =>
  before?.day === now.day && before.guesses.length === now.guesses.length;

export function useBoard(server: GameServer) {
  const [board, setBoard] = useState<Board>({ typed: '' });
  const { day, typed } = board;
  const sending = useRef(false);
  const pending = useRef(false);
  const reading = useRef(false);
  const revision = useRef(0);

  // Only the latest read can replace the board. A write takes priority over an older
  // read, and any wake-up during it waits until we know what happened to the guess.
  const readBoard = useCallback(async () => {
    if (sending.current) {
      pending.current = true;
      return;
    }
    const read = ++revision.current;
    reading.current = true;
    try {
      const now = await server.read<Wordy>('today');
      if (revision.current !== read) return;
      setBoard((before) =>
        sameTurn(before.day, now)
          ? { ...before, day: now, failed: false }
          : { day: now, typed: '' },
      );
    } catch {
      if (revision.current === read) setBoard((before) => ({ ...before, failed: true }));
    } finally {
      if (revision.current === read) reading.current = false;
    }
  }, [server]);

  const refresh = useCallback(() => void readBoard(), [readBoard]);
  useRollover(refresh, day?.day);
  useEffect(() => {
    const visible = () => {
      if (!document.hidden) refresh();
    };
    refresh();
    document.addEventListener('visibilitychange', visible);
    window.addEventListener('online', visible);
    return () => {
      document.removeEventListener('visibilitychange', visible);
      window.removeEventListener('online', visible);
    };
  }, [refresh]);

  const press = useCallback(
    (key: string) => {
      if (day?.outcome !== 'playing' || sending.current) return;
      if (key !== 'Enter') {
        if (key === 'Backspace' || /^[a-zA-Z]$/.test(key))
          setBoard((before) => ({
            ...before,
            invalid: false,
            unsent: false,
            rejected: undefined,
            typed: typing(before.typed, key),
          }));
        return;
      }
      if (typed.length < LETTERS) {
        setBoard((before) => ({ ...before, rejected: (before.rejected ?? 0) + 1 }));
        return;
      }
      // A dictionary refusal says nothing about the current turn. Replace any
      // refresh this write supersedes, even when the guess was not a word.
      pending.current = reading.current;
      reading.current = false;
      revision.current++;
      sending.current = true;
      const submit = async () => {
        try {
          const next = await server.send<Wordy>('guess', {
            word: typed,
            day: day.day,
            turn: day.guesses.length,
          });
          setBoard({ day: next, typed: '', fresh: next.guesses.length - 1 });
        } catch (error) {
          if (error instanceof GameRefused && error.code === 'not_a_word') {
            setBoard((before) => ({
              ...before,
              invalid: true,
              failed: false,
              unsent: false,
              rejected: (before.rejected ?? 0) + 1,
            }));
          } else {
            // Never replay a write. If it reached the server, adopt the marked row. If
            // it didn't, leave the word in place for the player to submit again.
            pending.current = true;
            setBoard((before) => ({ ...before, unsent: true }));
          }
        } finally {
          sending.current = false;
          if (pending.current) {
            pending.current = false;
            refresh();
          }
        }
      };
      void submit();
    },
    [day, refresh, server, typed],
  );

  return { board, press, refresh };
}
