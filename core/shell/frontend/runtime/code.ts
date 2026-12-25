import { createElement, use, type ComponentType, type ReactPromise } from 'react';

/** Loads code as it's first needed, and keeps the load its components are drawn from. */
export interface Load<M, A extends unknown[] = []> {
  (...given: A): Promise<M>;
  kept?: ReactPromise<M>;
  /** The load a component was last drawn from, or waits for. */
  drawn?: ReactPromise<M>;
}

/** `read`, keeping its first load that worked: one that failed gives way to the next asked for. */
export function loads<M, A extends unknown[] = []>(read: (...given: A) => Promise<M>): Load<M, A> {
  const load: Load<M, A> = (...given) => {
    const asked = read(...given);
    // Marked as React marks what it has waited for: `use` answers at once from one marked so.
    asked.then(
      (value) => {
        void Object.assign(asked, { status: 'fulfilled', value });
        if (load.kept?.status !== 'fulfilled') load.kept = asked;
      },
      (reason: unknown) => {
        void Object.assign(asked, { status: 'rejected', reason });
        // Asked for ahead and drawn by nothing yet, as by a pointer over a button, it's let go:
        // drawn next, the component asks again.
        if (load.kept === asked && load.drawn !== asked) load.kept = undefined;
      },
    );
    if (!load.kept || load.kept.status === 'rejected') load.kept = asked;
    return asked;
  };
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
    if (!load.kept) void load();
    load.drawn = load.kept;
    return createElement(pick(use(load.kept!)), props);
  };
