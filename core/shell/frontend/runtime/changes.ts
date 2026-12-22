import { useRef, useState } from 'react';

/** One change made here: how it changes the value as read, whether it saved, and, once the last
 * of those saving with it has too, the reading that one saved over. */
type Change<T> = {
  id: number;
  scope: string;
  apply: (value: T) => T;
  saved?: true;
  over?: number;
};
/** Whether `change` still shows over the reading numbered `reading`: until it is saved, with
 * those saving with it, and that reading is read again. */
const shows = <T>(change: Change<T>, reading: number) =>
  change.over === undefined || change.over === reading;

/**
 * Changes that show the moment they're made, over `read`, the value as last read, while they save
 * one after another in the order made. Each shows over the reading and every change made before
 * it, so an earlier one's answer never undoes a later one. One that fails is dropped, leaving the
 * reading and the others; one that saved shows until `read` is read again after the last of
 * those saving with it is saved, so a reading that comes while another still saves never undoes
 * it, and `apply` leaves a reading that already holds its change as it is; or, made with
 * `until: 'saved'`, it goes once saved, its save having put its answer into `read` itself. A
 * reading is each value of `read` unlike the one before, so one that comes back to an earlier
 * value is still a new reading.
 * They belong to `scope`, as the DSP they were made at: in another, none of them shows. Once the
 * last of them is saved, `settled` is called, as to read the value again.
 */
export function useChanges<T>(read: T, scope = '', settled?: () => void) {
  const [changes, setChanges] = useState<Change<T>[]>([]);
  const queue = useRef(Promise.resolve());
  const next = useRef(0);
  const reading = useRef({ read, count: 0 });
  if (!Object.is(reading.current.read, read))
    reading.current = { read, count: reading.current.count + 1 };
  const current = reading.current.count;
  const unsaved = useRef(0);
  const live = changes.filter((each) => each.scope === scope && shows(each, current));
  const shown = live.reduce((value, each) => each.apply(value), read);
  /** Shows `apply` at once and saves it after those before it: `save` answers whether it did. */
  const change = (
    apply: (value: T) => T,
    save: () => Promise<boolean>,
    { until = 'read' }: { until?: 'read' | 'saved' } = {},
  ) => {
    next.current += 1;
    unsaved.current += 1;
    const id = next.current;
    setChanges((before) => [
      ...before.filter((each) => shows(each, reading.current.count)),
      { id, scope, apply },
    ]);
    queue.current = queue.current.then(async () => {
      const saved = await save();
      const over = reading.current.count;
      unsaved.current -= 1;
      const last = !unsaved.current;
      setChanges((before) =>
        before
          .filter((each) => each.id !== id || (saved && until === 'read'))
          .map((each): Change<T> => (each.id === id ? { ...each, saved: true } : each))
          .map((each) => (last && each.saved ? { ...each, over: each.over ?? over } : each)),
      );
      if (last) settled?.();
    });
  };
  return { shown, change, saving: live.some((each) => !each.saved) };
}
