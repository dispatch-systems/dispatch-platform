// Refresh valid guesses from SCOWL (http://wordlist.aspell.net).
//
//   npx tsx features/games/tooling/wordy-lists.ts <scowl>/final
//
// New dictionary entries are guesses only. The daily answer list is curated by hand.
// Keep old guesses valid, including answers from puzzles already in progress.
import fs from 'node:fs';
import path from 'node:path';

const scowl = process.argv[2];
if (!scowl) throw new Error('Name SCOWL’s final/ folder.');
const here = path.dirname(new URL(import.meta.url).pathname);
const out = path.join(here, '../backend/wordy');

const GUESS_SIZES = [10, 20, 35, 40, 50, 55, 60, 70, 80];

/** The five-letter words of `kinds` at `sizes`: plain lower-case letters alone. */
function words(kinds: string[], sizes: number[]) {
  const found = new Set<string>();
  for (const kind of kinds)
    for (const size of sizes) {
      const file = path.join(scowl!, `${kind}-words.${size}`);
      if (!fs.existsSync(file)) continue;
      for (const word of fs.readFileSync(file, 'latin1').split('\n'))
        if (/^[a-z]{5}$/.test(word)) found.add(word);
    }
  return found;
}

const guesses = words(['english', 'american', 'british', 'british_z', 'canadian'], GUESS_SIZES);
const file = path.join(out, 'guesses.txt');
for (const word of fs.readFileSync(file, 'utf8').split(/\s+/)) {
  if (word) guesses.add(word);
}

fs.writeFileSync(file, `${[...guesses].sort().join('\n')}\n`);
fs.copyFileSync(path.join(scowl, '../Copyright'), path.join(out, 'SCOWL-COPYRIGHT.txt'));
console.log(`${guesses.size} guesses`);
