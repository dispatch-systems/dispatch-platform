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
/** Slice's also says how much each cut took off, in percent, never a shape. */
export type CutScore = PaletteScore & { shares: number[] };
/** Pin City's also says how far off each pin was, never which city it was for. */
export type PinScore = PaletteScore & { miles: number[] };
function isPaletteScore(value: unknown): value is PaletteScore {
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

function isCutScore(value: unknown): value is CutScore {
  if (!isPaletteScore(value)) return false;
  const { shares } = value as CutScore;
  return (
    Array.isArray(shares) &&
    shares.length === 5 &&
    shares.every((share) => typeof share === 'number' && share >= 0 && share <= 50)
  );
}

function isPinScore(value: unknown): value is PinScore {
  if (!isPaletteScore(value)) return false;
  const { miles } = value as PinScore;
  return (
    Array.isArray(miles) &&
    miles.length === 5 &&
    miles.every((away) => Number.isInteger(away) && away >= 0 && away < 4000)
  );
}

// Only the color trace and totals travel to the share dialog, never puzzle text.
export type CategoryScore = {
  number: number;
  history: number[][];
  solved: number;
  streak: number;
  points: number;
  contrast: boolean;
};
export type GameShare = string | PaletteScore | CutScore | PinScore | CategoryScore;

function isCategoryScore(value: unknown): value is CategoryScore {
  if (!value || typeof value !== 'object') return false;
  const { number, streak, points, solved, history, contrast } = value as CategoryScore;
  return (
    Number.isSafeInteger(number) &&
    number > 0 &&
    Number.isSafeInteger(streak) &&
    streak >= 0 &&
    Number.isInteger(solved) &&
    solved >= 0 &&
    solved <= 4 &&
    [0, 25, 50, 75, 100].includes(points) &&
    typeof contrast === 'boolean' &&
    Array.isArray(history) &&
    history.length >= 4 &&
    history.length <= 7 &&
    history.every(
      (row) =>
        Array.isArray(row) &&
        row.length === 4 &&
        row.every((level) => Number.isInteger(level) && level >= 0 && level < 4),
    )
  );
}

export type ValidatedShare =
  | string
  | { game: 'huey'; score: PaletteScore }
  | { game: 'slice'; score: CutScore }
  | { game: 'pin-city'; score: PinScore }
  | { game: 'categories'; score: CategoryScore };

// Only the host knows which game sent this. Never infer it from fields provided by the frame.
export function validateShare(game: string, value: unknown): ValidatedShare | undefined {
  switch (game) {
    case 'categories':
      return isCategoryScore(value) ? { game, score: value } : undefined;
    case 'huey':
      return isPaletteScore(value) ? { game, score: value } : undefined;
    case 'slice':
      return isCutScore(value) ? { game, score: value } : undefined;
    case 'pin-city':
      return isPinScore(value) ? { game, score: value } : undefined;
    case 'vault':
    case 'wordy':
      return typeof value === 'string' ? value : undefined;
    default:
      return undefined;
  }
}
