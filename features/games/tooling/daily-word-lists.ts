// Writes Daily Word's two lists from word lists in the public domain: 12Dicts
// (http://wordlist.aspell.net/12dicts), less the two of its lists that are not, and ENABLE.
//
//   npx tsx features/games/tooling/daily-word-lists.ts <12dicts> <enable1.txt>
//
// `answers.txt` is what a day's word is picked from: the five-letter words most dictionaries
// agree on, American spelling, each in its plain form, less those in `daily-word-blocked.txt`,
// which no one should meet as the day's word at work. `guesses.txt` is every word a guess may
// be: those, their plurals and other forms, and the rarer words of the wider lists.
import fs from 'node:fs';
import path from 'node:path';

const [dicts, enable] = process.argv.slice(2);
if (!dicts || !enable) throw new Error('Name the 12Dicts folder and ENABLE’s word list.');
const here = path.dirname(new URL(import.meta.url).pathname);
const out = path.join(here, '../backend/daily_word');

const ANSWERS = ['American/6of12.txt', 'American/3esl.txt'];
const GUESSES = [
  ...ANSWERS,
  'American/2of12.txt',
  'International/3of6game.txt',
  'International/3of6all.txt',
  'International/5d+2a.txt',
  'International/2of4brif.txt',
];

/**
 * The five-letter words of `file`: plain lower-case letters alone. A list marks some of its
 * words with a sign after them, an abbreviation or a spelling few of its sources hold among
 * them: `marked` keeps those too.
 */
function words(file: string, marked: boolean) {
  const found = new Set<string>();
  for (const line of fs.readFileSync(file, 'latin1').split(/\r?\n/)) {
    const [, word, marks] = /^([a-z]{5})([^A-Za-z]*)$/.exec(line.trim()) ?? [];
    if (word && (marked || !marks)) found.add(word);
  }
  return found;
}
const all = (sets: Set<string>[]) => new Set(sets.flatMap((set) => [...set]));

const blocked = new Set(
  fs.readFileSync(path.join(here, 'daily-word-blocked.txt'), 'utf8').split(/\s+/).filter(Boolean),
);
const answers = [...all(ANSWERS.map((file) => words(path.join(dicts, file), false)))]
  .filter((word) => !blocked.has(word))
  .sort();
const guesses = [
  ...all([...GUESSES.map((file) => words(path.join(dicts, file), true)), words(enable, true)]),
].sort();

fs.writeFileSync(path.join(out, 'answers.txt'), `${answers.join('\n')}\n`);
fs.writeFileSync(path.join(out, 'guesses.txt'), `${guesses.join('\n')}\n`);
console.log(`${answers.length} answers, ${guesses.length} guesses`);
