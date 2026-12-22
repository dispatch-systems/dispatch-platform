import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

// Deliberately broad, overlapping HSV bands. A name must miss by another 20 degrees
// before it fails. Two-family names (like Blue Green) don't make a single promise.
const bands = new Map<string, [number, number]>([
  ['Red', [340, 23]],
  ['Orange', [8, 50]],
  ['Yellow', [32, 75]],
  ['Green', [55, 183]],
  ['Blue', [171, 265]],
  ['Purple', [232, 332]],
  ['Pink', [300, 22]],
  ['Violet', [223, 320]],
  ['Brown', [347, 58]],
  ['Cyan', [159, 203]],
  ['Teal', [154, 209]],
  ['Turquoise', [153, 206]],
  ['Lime', [48, 132]],
  ['Gold', [20, 65]],
  ['Rose', [300, 27]],
  ['Lavender', [208, 320]],
  ['Mint', [87, 193]],
  ['Peach', [347, 49]],
  ['Coral', [340, 36]],
]);

function matches(name: string, rgb: Buffer) {
  const words = name.split(' ').filter((w) => bands.has(w) || /^(Black|White|Gr[ae]y)$/.test(w));
  if (new Set(words).size !== 1) return true;
  const family = words[0]!;
  const peak = Math.max(...rgb);
  const span = peak - Math.min(...rgb);
  const value = (100 * peak) / 255;
  const saturation = peak ? (100 * span) / peak : 0;
  if (family === 'Black') return value <= 50;
  if (family === 'White') return value >= 70;
  if (family === 'Grey' || family === 'Gray') return saturation <= 40 || value < 35;
  if (saturation < 20 || value < 15) return true;
  const r = rgb[0]!,
    g = rgb[1]!,
    b = rgb[2]!;
  const sector = peak === r ? (g - b) / span : peak === g ? 2 + (b - r) / span : 4 + (r - g) / span;
  const hue = (sector * 60 + 360) % 360;
  const [start, end] = bands.get(family)!;
  if (start <= end ? start <= hue && hue <= end : hue >= start || hue <= end) return true;
  return [start, end].some((edge) => {
    const gap = Math.abs(hue - edge);
    return Math.min(gap, 360 - gap) < 20;
  });
}

function lightness(rgb: Buffer) {
  function linear(channel: number) {
    const v = channel / 255;
    return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
  }
  const y = 0.2126 * linear(rgb[0]!) + 0.7152 * linear(rgb[1]!) + 0.0722 * linear(rgb[2]!);
  return y > 0.008856 ? 116 * Math.cbrt(y) - 16 : 903.3 * y;
}

function key(name: string) {
  return name
    .normalize('NFKD')
    .toLowerCase()
    .replace(/[^\p{L}\d]/gu, '');
}

test('daily clues exclude disputed names, ambiguous spellings and contradictory colors', () => {
  const excluded = readFileSync('features/games/tooling/huey-quarantine.txt', 'utf8')
    .trim()
    .split('\n');
  const names = new Set(excluded.map((line) => key(line.slice(line.indexOf(' ') + 1))));
  const levels = new Map<string, number>();
  for (const line of readFileSync('features/games/backend/huey/colors.txt', 'utf8')
    .trim()
    .split('\n')) {
    const name = line.slice(7);
    const rgb = Buffer.from(line.slice(0, 6), 'hex');
    assert.ok(!names.has(key(name)), line);
    names.add(key(name));
    assert.ok(matches(name, rgb), line);
    levels.set(name, lightness(rgb));
  }
  for (const [name, level] of levels) {
    const match = /^(Light|Dark) (.+)$/.exec(name);
    if (!match) continue;
    const base = levels.get(match[2]!);
    if (base !== undefined)
      assert.ok((match[1] === 'Light' ? base - level : level - base) < 10, name);
  }
});
