// A page of a running preview as a PNG, for `dispatchdev shot`, which signs the account in and
// hands this the session: the browser tests' Chromium opens the page at the size and in the
// theme it is told, on the tab it is told, clicks what it is told to, and saves what it shows
// once the page is ready, a pixel of the PNG to a pixel of the window.
import { parseArgs } from 'node:util';
import { chromium, type Locator, type Page } from '@playwright/test';

const { values } = parseArgs({
  options: {
    url: { type: 'string' },
    /** The session, as a Playwright storage state file. */
    storage: { type: 'string' },
    /** The dev server's host, which answers every DSP's own address under localhost. */
    host: { type: 'string' },
    size: { type: 'string' },
    theme: { type: 'string' },
    /** A tab of the page by its id: the address opens Settings' pages, and this clicks the rest. */
    tab: { type: 'string' },
    /** A control by its accessible name, clicked once the page is ready, each in turn. */
    click: { type: 'string', multiple: true, default: [] },
    /** Each page the header's Next turns to as well, saved beside the first as `-2.png` and on. */
    pages: { type: 'boolean' },
    out: { type: 'string' },
  },
});
const [width, height] = values.size!.split('x').map(Number) as [number, number];

/**
 * Resolves once no request has started or ended for half a second. A DSP's pages keep one open
 * for live updates, so the page is never without one.
 */
function settled(page: Page) {
  return new Promise<void>((resolve) => {
    let timer = setTimeout(done, 500);
    function wait() {
      clearTimeout(timer);
      timer = setTimeout(done, 500);
    }
    function done() {
      page.off('request', wait).off('requestfinished', wait).off('requestfailed', wait);
      resolve();
    }
    page.on('request', wait).on('requestfinished', wait).on('requestfailed', wait);
  });
}

/** What a person clicks: a button, link, tab, menu's item, list's option, row or toggle. */
const CLICKABLE = [
  'button',
  'link',
  'tab',
  'menuitem',
  'option',
  'row',
  'checkbox',
  'radio',
  'switch',
] as const;
/** The one control shown that `name` names: by its whole accessible name, else by a part of it. */
async function control(page: Page, name: string): Promise<Locator> {
  for (const exact of [true, false]) {
    // What opens a menu is its `<summary>`, which has no role.
    const menu = page.locator('summary').and(page.getByLabel(name, { exact }));
    const named = CLICKABLE.map((role) => page.getByRole(role, { name, exact }))
      .reduce((all, each) => all.or(each), menu)
      .filter({ visible: true });
    const count = await named.count();
    if (count === 1) return named;
    if (count > 1) throw new Error(`${count} controls are named ${JSON.stringify(name)}.`);
  }
  throw new Error(`Nothing to click is named ${JSON.stringify(name)}.`);
}

const browser = await chromium.launch({
  args: [`--host-resolver-rules=MAP *.localhost ${values.host}`],
});
try {
  const context = await browser.newContext({
    storageState: values.storage,
    viewport: { width, height },
    deviceScaleFactor: 1,
    colorScheme: values.theme as 'light' | 'dark',
  });
  const page = await context.newPage();
  // Ready once nothing has loaded for a while, its fonts are in and nothing on it is loading: on
  // Home, a widget is loading until its code is in and it shows something under its header.
  const ready = async () => {
    await settled(page);
    await page
      .waitForFunction(
        () =>
          document.fonts.status === 'loaded' &&
          !document.querySelector(
            '.loading, [aria-busy="true"], .home-widget-loading, .widget:not(:has(> :not(header)))',
          ),
      )
      .catch(() => {
        throw new Error(
          'The page was still loading after 30 seconds, or a widget still showed nothing under its header.',
        );
      });
  };
  await page.goto(values.url!);
  await ready();
  // An address of no page shows the app's words for that.
  const missing = page.getByRole('alert').filter({
    hasText: /^(Page not found|This page is not available for your role)\.$/,
  });
  if (await missing.count()) {
    // A link to each, and what opens a sidebar of pages, such as Settings, by its first page's id.
    const pages = await page.locator('.app-pages > *').evaluateAll((items) =>
      items.map((item) => {
        const id =
          item.getAttribute('data-opens') ??
          item.getAttribute('href')!.replace(/^#(dsp\/[^/]+\/)?/, '');
        return `${id} (${item.querySelector('span')!.textContent})`;
      }),
    );
    console.log(`There is no such page to open: the sidebar's are ${pages.join(', ')}.`);
  }
  // A widget's sizes are under its own name. Without them Home shows itself, or its notice.
  if (values.pages) {
    const instead = new Map([
      ['Home', 'Home has no such widget: it shows Home as it is.'],
      [
        'Currently under development',
        'Home shows no widget in a window this narrow, or this account has none.',
      ],
    ]);
    for (const heading of await page.getByRole('heading', { level: 1 }).allTextContents())
      if (instead.has(heading)) console.log(instead.get(heading));
  }
  if (values.tab) {
    const tab = page.locator(`[role="tab"][data-tab=${JSON.stringify(values.tab)}]`);
    if (await tab.count()) {
      if ((await tab.getAttribute('aria-selected')) !== 'true') {
        console.log(
          `The address doesn't open the tab ${values.tab}: a link lands a click from it.`,
        );
        await tab.click();
        await ready();
      }
    } else if (await page.locator('[role="tab"]').count()) {
      console.log(`The page has no tab ${values.tab}: it shows the one it opens on.`);
    }
  }
  for (const name of values.click) {
    await (await control(page, name)).click();
    await ready();
  }
  await page.screenshot({ path: values.out! });
  if (values.pages) {
    console.log(values.out);
    const next = page.locator('.page-heading').getByRole('button', { name: 'Next', exact: true });
    for (let at = 2; (await next.count()) && (await next.isEnabled()); at++) {
      await next.click();
      await ready();
      const out = values.out!.replace(/\.png$/, `-${at}.png`);
      await page.screenshot({ path: out });
      console.log(out);
    }
  }
} catch (error) {
  // Said alone, for `dispatchdev` to pass on.
  console.error(error instanceof Error ? error.message : error);
  process.exitCode = 1;
} finally {
  await browser.close();
}
