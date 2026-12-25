import test from 'node:test';
import assert from 'node:assert/strict';
import { createElement, Suspense, type ReactElement } from 'react';
import { renderToString } from 'react-dom/server';
import { component, loads } from '../../frontend/runtime/code.js';

const module = { Page: ({ name }: { name: string }) => createElement('p', null, name) };

test('a page draws at once when its code is in, and with what stands for it until then', async () => {
  const load = loads(async () => module);
  const Page = component(load, ({ Page }) => Page);
  const drawn = () =>
    renderToString(
      createElement(Suspense, { fallback: 'Loading…' }, createElement(Page, { name: 'Routes' })),
    );
  assert.match(drawn(), /Loading…/);
  await load();
  assert.doesNotMatch(drawn(), /Loading…/);
  assert.match(drawn(), /<p>Routes<\/p>/);
});

test('a page whose code failed to load asks for it again as it’s drawn, or on the next visit once that failed, and keeps what came', async () => {
  let offline = true;
  const load = loads(async () => {
    if (offline) throw new Error('offline');
    return module;
  });
  const Page = component(load, ({ Page }) => Page);
  const drawn = () => renderToString(createElement(Page, { name: 'Routes' }));
  // Warmed with nobody waiting for it, its failure is nobody's: one left unhandled fails this test.
  void load();
  await new Promise(setImmediate);
  assert.throws(drawn, /suspended/);
  // Waited for, it's the page's: asked for again at each draw, it would never end offline.
  await new Promise(setImmediate);
  assert.throws(drawn, /offline/);
  assert.throws(drawn, /offline/);

  // A visit asks for the page's code before it draws the page, which then waits for it.
  offline = false;
  const visit = load();
  assert.throws(drawn, /suspended/);
  await visit;
  assert.equal(drawn(), '<p>Routes</p>');
  // Code that is in stays, whatever a later load comes to.
  offline = true;
  await assert.rejects(load(), /offline/);
  assert.equal(drawn(), '<p>Routes</p>');
});

test('a page worded by the owners installed asks for its code again once those are others', async () => {
  let owners = 'the first';
  const answer: Record<string, () => void> = {};
  const load = loads(
    () => {
      const of = owners;
      return new Promise<{ Page: () => ReactElement }>((resolve) => {
        answer[of] = () => resolve({ Page: () => createElement('p', null, of) });
      });
    },
    () => owners,
  );
  const Page = component(load, ({ Page }) => Page);
  const drawn = () => renderToString(createElement(Page));
  const answered = async (of: string) => {
    answer[of]!();
    await new Promise(setImmediate);
  };
  // Warmed, and in, before the platform owner's own code is.
  void load();
  await answered('the first');
  owners = 'the second';
  assert.throws(drawn, /suspended/);
  // What the load before comes to, late, isn't what the page waits for.
  owners = 'the third';
  assert.throws(drawn, /suspended/);
  await answered('the second');
  assert.throws(drawn, /suspended/);
  await answered('the third');
  assert.equal(drawn(), '<p>the third</p>');
});
