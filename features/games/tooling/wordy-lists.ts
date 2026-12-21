// Writes Wordy's two lists from SCOWL (http://wordlist.aspell.net), whose `final/` folder
// holds its words by how common they are:
//
//   npx tsx features/games/tooling/wordy-lists.ts <scowl>/final
//
// `answers.txt` is what a day's word is picked from: the five-letter words of the sizes a
// small dictionary has, American spelling, less those in `wordy-blocked.txt`, which no
// one should meet as the day's word at work, and less-common words in `wordy-guess-only.txt`.
// `guesses.txt` is every word a guess may be: those
// of the larger sizes too, in American, British and Canadian spelling. SCOWL's copyright notice
// goes beside them, as its license asks.
import fs from 'node:fs';
import path from 'node:path';

const scowl = process.argv[2];
if (!scowl) throw new Error('Name SCOWL’s final/ folder.');
const here = path.dirname(new URL(import.meta.url).pathname);
const out = path.join(here, '../backend/wordy');

const ANSWER_SIZES = [10, 20, 35, 40, 50];
const GUESS_SIZES = [...ANSWER_SIZES, 55, 60, 70, 80];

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

const blocked = new Set(
  ['wordy-blocked.txt', 'wordy-guess-only.txt'].flatMap((file) =>
    fs.readFileSync(path.join(here, file), 'utf8').split(/\s+/).filter(Boolean),
  ),
);
const answers = [...words(['english', 'american'], ANSWER_SIZES)]
  .filter((word) => !blocked.has(word))
  .sort();
const guesses = [
  ...words(['english', 'american', 'british', 'british_z', 'canadian'], GUESS_SIZES),
].sort();

fs.writeFileSync(path.join(out, 'answers.txt'), `${answers.join('\n')}\n`);
fs.writeFileSync(path.join(out, 'guesses.txt'), `${guesses.join('\n')}\n`);
fs.copyFileSync(path.join(scowl, '../Copyright'), path.join(out, 'SCOWL-COPYRIGHT.txt'));
console.log(`${answers.length} answers, ${guesses.length} guesses`);
