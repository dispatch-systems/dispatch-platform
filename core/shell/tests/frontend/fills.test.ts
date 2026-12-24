import test from 'node:test';
import assert from 'node:assert/strict';

// An iPhone 874px tall, its page scrolled as Safari slides it.
const page = { clientHeight: 0, scrollHeight: 0 };
const phone = Object.assign(new EventTarget(), {
  outerHeight: 874,
  scrollY: 0,
  scrollTo: (_x: number, y: number) => void (phone.scrollY = y),
});
Object.assign(globalThis, { window: phone, document: { documentElement: page } });
const { keepToEnd } = await import('../../frontend/runtime/fills.js');

function slid(height: number, scrollHeight: number, to: number) {
  Object.assign(page, { clientHeight: height, scrollHeight });
  phone.scrollY = to;
  phone.dispatchEvent(new Event('scroll'));
  return phone.scrollY;
}

test('a page slid past its end over the keyboard goes back to it, unless the keyboard lies over the page', () => {
  const stop = keepToEnd();
  assert.equal(slid(384, 384, 98), 0);
  assert.equal(slid(138, 220, 180), 82);
  assert.equal(slid(138, 220, 40), 40);
  // An older Safari's page, as high with the keyboard as without, slid to show what's written.
  assert.equal(slid(714, 714, 330), 330);
  stop();
  assert.equal(slid(384, 384, 98), 98);
});
