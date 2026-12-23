// What a game's page and the Games page say to each other. A game's page holds no session of
// the member's, so it asks the Games page to call its own routes for it,
// `/api/dsp/games/<the game>/<path>`, and can reach nothing else.

/** A call a game asks for: a read of `path`, or a write to it with `body`. */
export type GameCall = { call: number; path: string; body?: unknown };
/** How it ended: what the route answered, or the code it refused with. */
export type GameAnswer = { call: number; value: unknown } | { call: number; refused: string };

/** A call a game may ask for: one part of a path under its own routes, nothing beyond them. */
export const isGameCall = (message: unknown): message is GameCall => {
  const asked = message as GameCall | null;
  return (
    typeof asked === 'object' &&
    asked !== null &&
    typeof asked.call === 'number' &&
    typeof asked.path === 'string' &&
    /^[a-z0-9-]+$/.test(asked.path)
  );
};

/** A result a game has to share: its text, or the scores its `share` makes a card of. */
export type GameShare = string | { number: number; [score: string]: unknown };
