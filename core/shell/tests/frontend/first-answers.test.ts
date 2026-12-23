import test from 'node:test';
import assert from 'node:assert/strict';

/** The answers a page opened at a DSP's address comes with. */
const ANSWERS = {
  '/api/site': { kind: 'dsp' },
  '/api/session': { csrf: 'fixture-csrf' },
  '/api/session/dsp': { token: 'fixture-view', dsp: { id: 'dsp_a' } },
  '/api/dsp/settings': { settings: [] },
};
/** The page's own answers, read afresh from a page holding `answers`. */
let pages = 0;
async function opened(t: test.TestContext, answers: unknown = ANSWERS) {
  const before = Object.getOwnPropertyDescriptor(globalThis, 'document');
  let element = answers
    ? { textContent: JSON.stringify(answers), remove: () => (element = null) }
    : null;
  Object.defineProperty(globalThis, 'document', {
    configurable: true,
    value: { getElementById: (id: string) => (id === 'first-answers' ? element : null) },
  });
  t.after(() => {
    if (before) Object.defineProperty(globalThis, 'document', before);
    else Reflect.deleteProperty(globalThis, 'document');
  });
  const page = `../../frontend/runtime/first-answers.js?page=${++pages}`;
  const read = (await import(page)) as typeof import('../../frontend/runtime/first-answers.js');
  assert.equal(element, null, 'the page keeps nothing of whoever opened it');
  return read;
}

test("each of the page's answers is given once, and only to what it answers", async (t) => {
  t.mock.method(performance, 'now', () => 500);
  const { firstAnswer } = await opened(t);
  assert.deepEqual(firstAnswer('/api/site'), ANSWERS['/api/site']);
  assert.equal(firstAnswer('/api/site'), undefined);
  // Another DSP than the one it opened, then the one it did.
  assert.equal(firstAnswer('/api/session/dsp', { dspId: 'dsp_b' }), undefined);
  assert.deepEqual(
    firstAnswer('/api/session/dsp', { dspId: 'dsp_a' }),
    ANSWERS['/api/session/dsp'],
  );
  // A write, another view and none, then the view they were read in.
  assert.equal(firstAnswer('/api/dsp/settings', { settings: [] }, 'fixture-view'), undefined);
  assert.equal(firstAnswer('/api/dsp/settings', undefined, 'other-view'), undefined);
  assert.equal(firstAnswer('/api/dsp/settings'), undefined);
  assert.deepEqual(
    firstAnswer('/api/dsp/settings', undefined, 'fixture-view'),
    ANSWERS['/api/dsp/settings'],
  );
  assert.equal(firstAnswer('/api/dsp/people', undefined, 'fixture-view'), undefined);
});

test("the page's answers are let go of by a write, and once it has been open a while", async (t) => {
  let now = 500;
  t.mock.method(performance, 'now', () => now);
  const written = await opened(t);
  written.forgetFirstAnswers();
  assert.equal(written.firstAnswer('/api/session'), undefined);

  const left = await opened(t);
  now = 11_000;
  assert.equal(left.firstAnswer('/api/session'), undefined);

  now = 500;
  const plain = await opened(t, null);
  assert.equal(plain.firstAnswer('/api/session'), undefined);
});
