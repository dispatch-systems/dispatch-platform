import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { validateShare } from '../../frontend/game/calls.js';

test('every city is in a state the map draws, by the name the map lights it by', () => {
  const read = (file: string) => readFileSync('features/games/' + file, 'utf8');
  const states = JSON.parse(read('frontend/frames/pin_city/states.json')) as Record<string, string>;
  assert.equal(Object.keys(states).length, 49);
  const cities = read('backend/pin_city/cities.txt').trim().split('\n');
  for (const [city, state] of cities.map((line) => line.split('|')))
    assert.ok(states[state!], `${city}, ${state}`);
});

test("share accepts Pin City's five scores with how far off each pin was", () => {
  const score = {
    number: 3,
    streak: 1,
    scores: [100, 92, 0, 40, 60],
    miles: [0, 65, 2700, 325, 225],
  };
  const validate = (value: unknown) => validateShare('pin-city', value);
  assert.deepEqual(validate(score), { game: 'pin-city', score });
  assert.equal(validate({ ...score, miles: undefined }), undefined);
  assert.equal(validate({ ...score, miles: [0, 65, 2700, 325] }), undefined);
  assert.equal(validate({ ...score, miles: [0, 65, 2700, 325, -1] }), undefined);
  assert.equal(validate({ ...score, miles: [0, 65, 2700, 325, 'Tulsa'] }), undefined);
});
