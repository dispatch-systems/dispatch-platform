import { test as base, expect, type Page } from '@playwright/test';
import { built, demo, fixture, type FixtureOptions } from './support.js';

export type Dispatch = Awaited<ReturnType<typeof fixture>>;
/** The server of the test now running: a worker runs one test at a time. */
let serving: Dispatch | undefined;
export const test = base.extend<{
  /** Set with `test.use`, or override in `test.extend`, to change the server under test. */
  dispatchOptions: Pick<FixtureOptions, 'seed' | 'env'>;
  /** A private server of the built artifact with its own state, port and mail. */
  dispatch: Dispatch;
  /** Set with `test.use` to load the sign-in van's model, for the tests about it. */
  signInAnimation: boolean;
}>({
  dispatchOptions: [{}, { option: true }],
  signInAnimation: [false, { option: true }],
  // Chromium renders the van in software here, which costs seconds of every sign-in and
  // has nothing to do with what most tests assert. Its renderer is served as a module
  // that never starts, so the page keeps the poster it shows until the van is ready and
  // fetches no model, while the van's own tests get the real one.
  page: async ({ page, signInAnimation }, use) => {
    if (!signInAnimation)
      await page.route('**/renderer-*.js', (route) =>
        route.fulfill({
          status: 200,
          contentType: 'text/javascript',
          body: 'export function startVan() {}\n',
        }),
      );
    await use(page);
    // A request still on its way as the test ends is let go here, where a test's own handler
    // would otherwise read an answer the closing browser has thrown away, and fail a test that
    // had passed.
    if (!page.isClosed()) await page.unrouteAll({ behavior: 'ignoreErrors' });
  },
  dispatch: async ({ dispatchOptions }, use) => {
    const app = await fixture({
      ...dispatchOptions,
      ...built,
      env: { ...built.env, ...dispatchOptions.env },
    });
    serving = app;
    try {
      await use(app);
    } finally {
      serving = undefined;
      await app.close();
    }
  },
  baseURL: async ({ dispatch }, use) => {
    await use(dispatch.env.DISPATCH_ORIGIN);
  },
});
export { demo, expect };
export { expectEverySize } from './widget-sizes.js';

/** Fill and submit the sign-in form the page already shows. */
export async function signIn(page: Page, email = demo.email) {
  await page.getByLabel('Email address').fill(email);
  await page.getByLabel('Password', { exact: true }).fill(demo.password);
  await page.getByRole('button', { name: 'Sign in', exact: true }).click();
}
/**
 * Open the app signed in, as the platform owner at the admin's address unless another seeded
 * account is named: the demo member at their DSP's own. The session is one the test's server
 * gave for their password, placed in the browser: only a test about signing in fills the form,
 * with `signIn`.
 */
export async function login(page: Page, email = demo.email) {
  const { headers } = await serving!.client(email);
  const address = headers.origin ?? serving!.env.DISPATCH_ORIGIN;
  const held = headers.cookie!;
  const cut = held.indexOf('=');
  await page.context().addCookies([
    {
      name: held.slice(0, cut),
      value: held.slice(cut + 1),
      url: address,
      httpOnly: true,
      sameSite: 'Strict',
    },
  ]);
  await page.goto(address);
}
/**
 * Has the page come without the answers it holds for someone signed in, so it asks for each, for a
 * test standing in for one: fetched here, it isn't asked for by a browser showing it.
 */
export async function askingFirst(page: Page) {
  await page.route(
    (url) => url.pathname === '/',
    async (route) => route.fulfill({ response: await route.fetch() }),
  );
}
/** The address of the DSP whose short code is `code`, beside the admin's the page is at. */
export function dspAddress(page: Page, code: string) {
  const admin = new URL(page.url());
  return `${admin.protocol}//${code}.localhost:${admin.port}/`;
}
/**
 * Waits for the app to have drawn `drawn`, a page as the app marks it (`dsp:<page>` or
 * `platform:<page>`), whatever the page shows.
 */
export async function atPage(page: Page, drawn: string) {
  await expect(page.locator('html')).toHaveAttribute('data-app-ready', drawn);
}
/** Waits for a DSP's Home page, whatever it shows. */
export const atHome = (page: Page) => atPage(page, 'dsp:overview');

/**
 * Places widgets on `client`'s Home page in `dspId`, as arranging it would keep them: each by its
 * id, at its column and row from the top left (0, 0 unless given), `columns` by `rows`. A page
 * loaded after shows them, with no trip through the editor.
 */
export async function placeWidgets(
  client: Awaited<ReturnType<Dispatch['client']>>,
  dspId: string,
  widgets: readonly { id: string; columns: number; rows: number; x?: number; y?: number }[],
) {
  const view = await client.select(dspId);
  const saved = await client.post('/api/dsp/preferences/home.layout', {
    revision: view.preferences['home.layout']?.revision ?? 0,
    value: {
      widgets: widgets.map(({ id, columns, rows, x = 0, y = 0 }) => ({
        id,
        x,
        y,
        w: columns,
        h: rows,
      })),
    },
  });
  expect(saved.status, saved.body).toBe(200);
  expect(saved.value.outcome, saved.body).toBe('saved');
}
/** From the platform's DSP list, choose a DSP and enter its view from its pane. */
export async function openDsp(page: Page, name: string) {
  await page
    .getByRole('region', { name: 'DSPs', exact: true })
    .getByRole('button', { name: new RegExp(name) })
    .click();
  await page
    .getByRole('region', { name: new RegExp(name) })
    .getByRole('button', { name: 'View', exact: true })
    .click();
}
/**
 * What `path` answers at the address the page is at, asked from the page itself, as the
 * dashboard there asks: with its session, at a DSP's address as at the admin's.
 */
export async function fromPage(page: Page, path: string) {
  return page.evaluate(async (path) => {
    const response = await fetch(path);
    return { status: response.status, value: await response.json().catch(() => null) };
  }, path);
}
/** Whether the browser would ask before the tab closes or reloads, as for unsaved changes. */
export const asksToClose = (page: Page) =>
  page.evaluate(() => !window.dispatchEvent(new Event('beforeunload', { cancelable: true })));
/** The link an email sends its reader to. */
export const linkIn = (text: string) =>
  /(https?:\/\/\S+#invite\?token=[A-Za-z0-9_-]{43})/.exec(text)![1]!;
