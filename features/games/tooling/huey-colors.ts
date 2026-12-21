// npx tsx features/games/tooling/huey-colors.ts <color-names>/src/colornames.csv
// meodai/color-names (MIT). Keep its LICENSE beside the generated list.
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';

const file = process.argv[2];
if (!file) throw new Error('Name the color-names CSV.');
const source = fs.readFileSync(file);
const reviewed = 'f34bd13b369da0c35475b9008b0693228a0a5fecf59fb2a3eb1c80eea4e72fc9';
if (createHash('sha256').update(source).digest('hex') !== reviewed)
  throw new Error('Review changed names and values before updating the Huey source digest.');
const here = path.dirname(new URL(import.meta.url).pathname);
const blocked = new Set(
  fs.readFileSync(path.join(here, 'wordy-blocked.txt'), 'utf8').trim().split(/\s+/),
);
const avoid = fs.readFileSync(path.join(here, 'huey-blocked.txt'), 'utf8').trim().split(/\s+/);
const shades = new Map<string, string>();
const names = new Set<string>();
for (const row of source.toString('utf8').trim().split(/\r?\n/).slice(1)) {
  const match = /^([^",]+),#([\da-f]{6}),x?$/i.exec(row);
  if (!match) continue;
  const name = match[1]!.trim();
  const hex = match[2]!.toUpperCase();
  const key = name.normalize('NFKD').toLowerCase().replace(/\p{M}/gu, '');
  if (name.length > 28 || !/^[\p{L}\p{M} ’'-]+$/u.test(name)) continue;
  if (
    key.split(/[^a-z]+/).some((word) => blocked.has(word)) ||
    avoid.some((part) => key.includes(part))
  )
    continue;
  if (names.has(key) || shades.has(hex)) continue;
  shades.set(hex, name);
  names.add(key);
}
// Filter after deduplication so excluding a shade cannot promote an alias.
const quarantine = new Set(
  fs
    .readFileSync(path.join(here, 'huey-quarantine.txt'), 'utf8')
    .trim()
    .split(/\r?\n/)
    .map((row) => row.slice(row.indexOf(' ') + 1)),
);
const lines = [...shades]
  .filter(([, name]) => !quarantine.has(name))
  .map(([hex, name]) => hex + ' ' + name);
fs.writeFileSync(path.join(here, '../backend/huey/colors.txt'), lines.join('\n') + '\n');
console.log(lines.length + ' shades');
