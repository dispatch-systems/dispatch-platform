import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { atPoint, fromHex, hex, marker } from '../../frontend/frames/huey/wheel.js';

test('the color under the pointer and the selected color agree all around the wheel, including a drag past the rim', () => {
  for (let i = 0; i < 500; i++) {
    const x = Math.random() * 4 - 2,
      y = Math.random() * 4 - 2;
    const tint = atPoint(x, y, 0);
    const dot = marker(tint);
    const scale = Math.max(1, Math.hypot(x, y));
    assert.ok(Math.hypot(dot.x - x / scale, dot.y - y / scale) < 1e-10);
    assert.match(hex(tint, Math.random() * 100), /^[0-9A-F]{6}$/);
  }
  assert.equal(hex(atPoint(0, 0, 90), 100), 'FFFFFF');
  assert.equal(hex(atPoint(0, -1, 0), 100), 'FF00FF');
  assert.equal(hex(atPoint(0, 1, 0), 100), '00FF00');
  assert.equal(hex(atPoint(0, 0.5, 0), 50), '408040');
  assert.equal(hex(atPoint(1, 1, 0), 0), '000000');
});

test('every named target can be selected exactly at the precision of the wheel controls', () => {
  const shades = readFileSync('features/games/backend/huey/colors.txt', 'utf8');
  const previous = { hue: 15, saturation: 0.75 };
  for (const line of shades.trim().split('\n')) {
    const target = line.slice(0, 6);
    const selected = fromHex(target, previous);
    assert.ok(selected);
    const dot = marker(selected);
    assert.equal(hex(atPoint(dot.x, dot.y, previous.hue), selected.brightness), target, line);
  }
  assert.deepEqual(fromHex('#000000', previous), { ...previous, brightness: 0 });
  assert.deepEqual(fromHex('ffffff', previous), { hue: 15, saturation: 0, brightness: 100 });
});
