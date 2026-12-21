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

// Only scores cross the frame boundary for a Huey share. The page draws the PNG.
export type PaletteScore = { number: number; streak: number; scores: number[] };
export function isPaletteScore(value: unknown): value is PaletteScore {
  if (!value || typeof value !== 'object') return false;
  const { number, streak, scores } = value as PaletteScore;
  return (
    Number.isSafeInteger(number) &&
    number > 0 &&
    Number.isSafeInteger(streak) &&
    streak >= 0 &&
    Array.isArray(scores) &&
    scores.length === 5 &&
    scores.every((p) => Number.isInteger(p) && p >= 0 && p <= 100)
  );
}
