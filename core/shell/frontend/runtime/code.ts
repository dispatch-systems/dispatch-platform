import { createElement, use, type ComponentType, type ReactPromise } from 'react';

/** Loads code as it's first needed, and keeps the load its components are drawn from. */
export interface Load<M, A extends unknown[] = []> {
  (...given: A): Promise<M>;
  kept?: ReactPromise<M>;
  /** The load a component was last drawn from, or waits for. */
  drawn?: ReactPromise<M>;
  /** Whether the one kept waited for what is another by now. */
  past?: () => boolean;
}

/**
 * `read`, keeping its first load that worked: one that failed gives way to the next asked for.
 * One that waits for more than code, as for what the owners installed put in a slot, is kept
 * only while `of` answers the same.
 */
export function loads<M, A extends unknown[] = []>(
  read: (...given: A) => Promise<M>,
  of?: () => unknown,
): Load<M, A> {
  let keptOf: unknown;
  const load: Load<M, A> = (...given) => {
    const asked = read(...given);
    const askedOf = of?.();
    // Marked as React marks what it has waited for: `use` answers at once from one marked so.
    asked.then(
      (value) => {
        void Object.assign(asked, { status: 'fulfilled', value });
        if (load.kept?.status !== 'fulfilled' && askedOf === keptOf) load.kept = asked;
      },
      (reason: unknown) => {
        void Object.assign(asked, { status: 'rejected', reason });
        // Asked for ahead and drawn by nothing yet, as by a pointer over a button, it's let go:
        // drawn next, the component asks again.
        if (load.kept === asked && load.drawn !== asked) load.kept = undefined;
      },
    );
    if (!load.kept || load.kept.status === 'rejected' || load.past?.()) {
      load.kept = asked;
      keptOf = askedOf;
    }
    return asked;
  };
  if (of) load.past = () => of() !== keptOf;
  return load;
}

/**
 * The component `pick` takes from code loaded so. With its code in it's drawn at once, where
 * React's `lazy` waits a turn even then, and keeps what stands for it on screen for 300 ms.
 */
export const component = <M, P extends object>(
  load: Load<M>,
  pick: (module: M) => ComponentType<P>,
) =>
  function Loaded(props: P) {
    // One that failed as it was drawn is thrown to the page's boundary: asking again here would
    // never end offline.
    if (!load.kept || load.past?.()) void load();
    load.drawn = load.kept;
    return createElement(pick(use(load.kept!)), props);
  };
