export const symbols = ['●', '▲', '■', '◆'];

export function shuffled(order: number[]) {
  const tiles = [...order];
  for (let i = tiles.length - 1; i > 0; i--) {
    const j = Math.floor(Math.random() * (i + 1));
    [tiles[i], tiles[j]] = [tiles[j]!, tiles[i]!];
  }
  return tiles;
}

/** How wide a letter is at the most, in ems of a tile's type. */
function wide(letter: string) {
  if (/[I'’., ]/.test(letter)) return 0.33;
  if (/[BEFJLPRSTZ\d()/-]/.test(letter)) return 0.66;
  return /[^MW\P{L}]/u.test(letter) ? 0.77 : 1.04;
}
const width = (text: string) => [...text].reduce((sum, letter) => sum + wide(letter), 0);

/** How wide a tile's text is, in ems: its longest word, or a long phrase on two lines. */
export const tileWidth = (text: string) =>
  Math.max(width(text) / 2, ...text.split(/[ /-]/).map(width));

// A vowel and what closes its syllable, before one that opens with a consonant.
const opens = '(?:[CPST]H|QU|S[CKPT]R?|[BCDFGPT][LR]|[^AEIOUY])[AEIOUY]';
const syllable = new RegExp(`[AEIOUY][^AEIOUY]{0,3}?(?=${opens})`, 'g');

/** A tile's text, its long words with where a hyphen may break them on the smallest phones. */
export const tileText = (text: string) =>
  text.replace(/[A-Z]{9,}/g, (word) =>
    word.replace(syllable, (part, at: number) => {
      const end = at + part.length;
      return end > 2 && word.length - end > 2 ? part + '\u00ad' : part;
    }),
  );
