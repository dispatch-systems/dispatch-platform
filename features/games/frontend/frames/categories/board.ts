export const symbols = ['●', '▲', '■', '◆'];

export function shuffled(order: number[]) {
  const tiles = [...order];
  for (let i = tiles.length - 1; i > 0; i--) {
    const j = Math.floor(Math.random() * (i + 1));
    [tiles[i], tiles[j]] = [tiles[j]!, tiles[i]!];
  }
  return tiles;
}

export function tileSize(word: string) {
  const longest = Math.max(...word.split(/[ -]/).map((w) => w.length));
  if (longest > 9 || word.length > 17) return 'small';
  if (longest > 6 || word.length > 10) return 'medium';
  return 'large';
}
