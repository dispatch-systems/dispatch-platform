import test from 'node:test';
import assert from 'node:assert/strict';
import { extend, point } from '../../frontend/electronic/ink.js';
import type { Ink } from '../../api/electronic.js';

test('drawn coordinates stay inside the PDF signature box at any size', () => {
  let seed = 447;
  const random = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
  for (let i = 0; i < 2000; i++) {
    const rect = {
      left: random() * 800,
      top: random() * 200,
      width: 30 + random() * 300,
      height: 20 + random() * 100,
    };
    const u = random() * 2 - 0.5,
      v = random() * 2 - 0.5;
    const [x, y] = point(rect.left + u * rect.width, rect.top + v * rect.height, rect);
    assert.equal(x, Math.min(300, Math.max(0, Math.round(u * 300))));
    assert.equal(y, Math.min(100, Math.max(0, Math.round(v * 100))));
  }
  let ink: Ink = [];
  for (let i = 0; i < 3000; i++) ink = extend(ink, [i % 300, 10]);
  assert.equal(ink.flat().length, 2048);
});
