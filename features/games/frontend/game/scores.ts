/** What a day of five rounds comes to, each scored up to 100. */
export type RoundScores = { number: number; streak: number; scores: number[] };

export function isRoundScores(value: unknown): value is RoundScores {
  if (!value || typeof value !== 'object') return false;
  const { number, streak, scores } = value as RoundScores;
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

/** It in words, under the game's `name`. */
export function scoresText(name: string, { number, streak, scores }: RoundScores) {
  const total = scores.reduce((sum, p) => sum + p, 0);
  return `${name} #${number}  ·  ${total}/500\n\n${scores.join('  ·  ')}\n🏆 Best ${Math.max(...scores)}  ·  🔥 ${streak} ${streak === 1 ? 'day' : 'days'}`;
}
