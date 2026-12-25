import test, { type TestContext } from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import type { AddressInfo } from 'node:net';
import { jobEnded } from '../../../../core/collection/tests/support/collect.js';
import { fixture, until } from '../../../../core/shell/tests/support/support.js';
import {
  executionPage,
  itineraryApi,
  listResponse,
  summariesApi,
  type Quirks,
} from '../support/cortex-execution.js';

const native = process.env.DISPATCH_TEST_NATIVE !== '1';
const delivered = (id: string, time: number) => ({
  taskId: id,
  taskType: 'DROP_OFF',
  taskState: 'DELIVERED',
  executionStatus: 'COMPLETE',
  actualExecutionTime: time / 1000,
  transporterId: null,
});
type Answer = (url: URL) => Promise<{ json: unknown } | { html: string } | { status: number }>;
// A Cortex site answered by `answer`, and a DSP whose Cortex connection signs in to it.
// Its landing page keeps a session the next job starts from, with no browser. A collection asks
// the list's page for the key to read with no page before it opens one: only a `keyed` site has
// one, so the others are read with a page, and that ask is none of `answer`'s.
async function site(t: TestContext, answer: Answer, keyed = false) {
  const seen = { landings: 0, companies: 0 };
  // Asks of the application's API action it ignored, by route.
  const ignored: Record<string, number> = {};
  const server = http.createServer(async (req, res) => {
    const url = new URL(req.url!, 'http://fixture.test');
    if (url.pathname === '/fixture-ignored') {
      const id = url.searchParams.get('itineraryId')!;
      ignored[id] = (ignored[id] ?? 0) + 1;
      res.writeHead(204);
      res.end();
      return;
    }
    if (url.pathname === '/workforce/listCompanies') {
      seen.companies++;
      const signedIn = req.headers.cookie?.includes('authenticated=yes');
      res.writeHead(signedIn ? 200 : 401, { 'content-type': 'application/json' });
      res.end(signedIn ? JSON.stringify({ records: [{ companyId: 'provider-1' }] }) : '');
      return;
    }
    // A browser that rendered the console says so; the session check's read runs no script.
    if (url.pathname === '/landed') {
      seen.landings++;
      res.writeHead(204);
      res.end();
      return;
    }
    if (url.pathname === '/dspconsolev2') {
      res.setHeader('set-cookie', 'authenticated=yes; Path=/; Max-Age=3600');
      res.setHeader('content-type', 'text/html');
      res.end(
        '<title>DSP Console</title><nav><a href="/scheduling/calendar-view/week">Weekly schedule</a></nav><a href="/ap/signin">Sign out</a><script>fetch("/landed")</script>',
      );
      return;
    }
    if (
      !url.pathname.startsWith(itineraryApi) &&
      url.pathname !== summariesApi &&
      !url.pathname.startsWith('/operations/execution/itineraries')
    ) {
      res.writeHead(404);
      res.end();
      return;
    }
    // What a read with no page asks a page with: a browser's navigation accepts more.
    if (req.headers.accept === 'text/html,application/xhtml+xml') {
      const key = { hmacSession: { sessionKey: 'fixture-key', sessionId: 'fixture-session' } };
      res.setHeader('content-type', 'text/html');
      res.end(
        `<title>DSP Console</title>${keyed ? `<script type="a-state">${JSON.stringify(key)}</script>` : ''}`,
      );
      return;
    }
    const answered = await answer(url);
    if ('status' in answered) {
      res.writeHead(answered.status);
      res.end();
    } else if ('json' in answered) {
      res.setHeader('content-type', 'application/json');
      res.end(JSON.stringify(answered.json));
    } else {
      res.setHeader('content-type', 'text/html');
      res.end(answered.html);
    }
  });
  await new Promise<void>((r) => server.listen(0, '127.0.0.1', r));
  t.after(() => {
    server.closeAllConnections();
    server.close();
  });
  const f = await fixture({
    env: {
      DISPATCH_FIXTURE_PROVIDER_URL: `http://fixture.dispatch.invalid:${(server.address() as AddressInfo).port}`,
      DISPATCH_BWRAP_EXECUTABLE:
        process.env.DISPATCH_BWRAP_EXECUTABLE ?? '/usr/local/libexec/dispatch-dev/bwrap',
    },
  });
  t.after(f.close);
  const owner = await f.client();
  const dsp = owner.session.dsps.find((d: any) => d.permanent);
  await owner.select(dsp.id);
  const saved = await owner.post('/api/dsp/connections/cortex', {
    username: 'fixture@example.test',
    password: 'fixture-password',
  });
  assert.equal(saved.value.status, 'ready', saved.body);
  // Collects `date`'s meals and waits for the job to end.
  const collect = async (date: string, requestId: string, wait = 70000) => {
    const response = await owner.post('/api/dsp/cortex/meal-breaks/collect', {
      date,
      station: 'TST1',
      serviceAreaId: 'area-1',
      provider: 'provider-1',
      timezone: 'America/Los_Angeles',
      requestId,
    });
    assert.equal(response.status, 202, response.body);
    return jobEnded(owner, '/api/dsp/jobs', response.value.id, wait);
  };
  return { f, owner, dsp, collect, seen, ignored };
}

test(
  'Cortex BrowserOS captures changed meals, multiple itineraries, and four meal timestamps before atomic publication',
  { skip: native, timeout: 180000 },
  async (t) => {
    let release!: () => void;
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    t.after(() => release());
    let lists = 0;
    let mode = 'growing';
    const visits: Record<string, number> = {};
    const start = Date.parse('2026-01-10T22:34:00Z');
    const br = (id: string, on: number, off: number | null) => ({
      punchId: id,
      breakId: 'break-' + id,
      type: 'MEAL',
      state: off === null ? 'ON' : 'OFF',
      timeStampOn: on,
      timeStampOff: off,
      sequenceNumber: 1,
    });
    const summaries = () => {
      const grown = mode !== 'growing' || lists >= 2;
      return [
        {
          itineraryId: 'itinerary-1',
          transporterId: 'driver-1',
          routeCode: 'CX1',
          companyId: 'provider-1',
          // Still out, so each collection reads it again.
          executionStatus: 'IN_PROGRESS',
          // Deliveries keep advancing during a working day; only meal and
          // route facts may restart a read.
          stopProgress: { total: 2, completed: lists },
          latestTaskExecutionTime: start + 2400000 + lists,
          lastStopExecutionTime: start + 2400000 + lists,
          breaks: grown
            ? [
                br('meal#1', start, start + 900000),
                br('meal#2', start + 3600000, start + 4500000),
                { ...br('start-punch', start + 600, null), breakId: 'break-meal#1' },
              ]
            : [br('meal#1', start, start + 900000)],
        },
        {
          itineraryId: 'itinerary-2',
          transporterId: 'driver-1',
          routeCode: 'CX2',
          companyId: 'provider-1',
          executionStatus: 'COMPLETE',
          stopProgress: { total: 2, completed: 2 },
          latestTaskExecutionTime: start + 2400000,
          breaks: [],
        },
      ];
    };
    const { f, owner, dsp, collect, seen } = await site(t, async (url) => {
      if (url.pathname.startsWith(itineraryApi)) {
        const id = url.searchParams.get('itineraryId')!;
        visits[id] = (visits[id] || 0) + 1;
        const c = summaries().find((s) => s.itineraryId === id)!;
        const details: any = {
          ...c,
          breaks: [...c.breaks].reverse(),
          localDate: [2026, 1, 10],
          serviceAreaId: 'area-1',
          stops: [
            { tasks: [delivered('task.0', start - 240000), delivered('task.1', start - 60000)] },
            {
              tasks: [
                delivered('task.1', start - (mode === 'conflicting' ? 30000 : 60000)),
                delivered('task.2', start + 960000),
                delivered('task.3', start + 1080000),
                delivered('task.4', start + 4560000),
              ],
            },
          ],
          // Amazon's unplanned dwell locations are separate from delivery tasks.
          unknownStops: [
            {
              unknownStopId: 'unknown-1',
              enterTime: start / 1000,
              exitTime: (start + 900000) / 1000,
              previousPlannedStopNumber: 1,
            },
          ],
          inactiveTasks: [
            delivered('removed-task', start - (mode === 'inactive-near' ? 30000 : 7200000)),
          ],
          stopProgress: { total: mode === 'unavailable' ? 3 : 2 },
        };
        if (mode === 'invalid') details.breaks = [br('bad', start, start - 1000)];
        if (mode === 'meal-conflict' && id === 'itinerary-1')
          details.breaks.push({
            ...br('conflicting-punch', start, start + 1900000),
            breakId: 'break-meal#1',
          });
        return { json: { itineraryDetails: details } };
      }
      if (url.pathname === summariesApi) {
        if (lists === 3) await gate;
        return { json: listResponse(summaries(), { 'driver-1': 'Fixture Driver' }) };
      }
      if (!url.pathname.includes('/documentType/')) lists++;
      return { html: executionPage() };
    });
    const first = collect('2026-01-10', 'first');
    await until(async () => {
      const comparison = await owner.read('/api/dsp/paycom/meal-breaks?date=2026-01-10');
      return comparison.rows.some((row: any) => row.cortex.length === 2);
    }, 40000);
    assert.equal(
      (await owner.get('/api/dsp/cortex/meal-breaks?date=2026-01-10')).value.length,
      0,
      'The complete snapshot is still unpublished',
    );
    assert(
      (await owner.get('/api/dsp/jobs')).value.some(
        (job: any) => job.kind === 'cortex.meal_breaks.collect' && job.status === 'running',
      ),
    );
    release();
    assert.equal((await first).status, 'succeeded');
    assert(visits['itinerary-1']! >= 2, 'Changed existing meals must be re-read');
    // A route without meals has no deliveries to bound: the list alone records it.
    assert.equal(visits['itinerary-2'], undefined, 'A route without meals is never read');
    const publications = () => owner.get('/api/dsp/cortex/meal-breaks?date=2026-01-10');
    const initial = (await publications()).value;
    assert.equal(initial[0].itineraryCount, 2);
    assert.equal(initial[0].mealCount, 2);
    assert.equal(initial[0].verifiedGapPairs, 2);
    f.database(`dsps/${dsp.id}/data/cortex/cortex.sqlite`, (db) => {
      const rows = db
        .prepare(
          'SELECT last_delivery_at,started_at,ended_at,first_delivery_at FROM meal_records ORDER BY meal_id',
        )
        .all();
      assert.deepEqual(
        rows.map((r) => ({ ...r })),
        [
          {
            last_delivery_at: '2026-01-10T22:33:00.000Z',
            started_at: '2026-01-10T22:34:00.000Z',
            ended_at: '2026-01-10T22:49:00.000Z',
            first_delivery_at: '2026-01-10T22:50:00.000Z',
          },
          {
            last_delivery_at: '2026-01-10T22:52:00.000Z',
            started_at: '2026-01-10T23:34:00.000Z',
            ended_at: '2026-01-10T23:49:00.000Z',
            first_delivery_at: '2026-01-10T23:50:00.000Z',
          },
        ],
      );
      assert.equal((db.prepare('SELECT count(*) n FROM meal_delivery_events').get() as any).n, 0);
      assert.equal((db.prepare('SELECT count(*) n FROM meal_breaks').get() as any).n, 0);
      const links = db
        .prepare('SELECT itinerary_id id,url FROM meal_sources ORDER BY itinerary_id')
        .all() as { id: string; url: string }[];
      assert.deepEqual(
        links.map((l) => l.id),
        ['itinerary-1', 'itinerary-2'],
      );
      for (const { id, url } of links) {
        const link = new URL(url);
        assert.equal(
          link.pathname,
          `/operations/execution/itineraries/${id}/documentType/Itinerary`,
        );
        assert.equal(link.searchParams.get('selectedDay'), '2026-01-10');
      }
    });
    // Punches the rules can't read leave that route's meals unknown, named for the rule;
    // the day is still published.
    for (const [shape, rule] of [
      ['invalid', 'meal_end_before_start'],
      ['meal-conflict', 'meal_repeat_conflict'],
    ] as const) {
      mode = shape;
      const job = await collect('2026-01-10', shape);
      assert.equal(job.status, 'succeeded', JSON.stringify(job));
      const [publication] = (await publications()).value;
      assert.equal(publication.itineraryCount, 2);
      assert.equal(publication.mealCount, 0);
      f.database(`dsps/${dsp.id}/data/cortex/cortex.sqlite`, (db) => {
        const unknown = db
          .prepare('SELECT itinerary_id,rule FROM meal_unreadable WHERE publication_id=?')
          .all(publication.id)
          .map((row) => ({ ...(row as object) }));
        assert.deepEqual(unknown, [{ itinerary_id: 'itinerary-1', rule }], shape);
      });
    }
    // The job starts from the saved session, and with no key to read the day with, its browser
    // does too: each checks it once, and the browser opens the day's page alone.
    const before = { ...seen };
    mode = 'unavailable';
    assert.equal((await collect('2026-01-10', 'unknown')).status, 'succeeded');
    assert.ok(before.landings > 0, 'The sign-in on the page rendered the console');
    assert.deepEqual(seen, { landings: before.landings, companies: before.companies + 2 });
    assert.equal((await publications()).value[0].verifiedGapPairs, 0);
    mode = 'inactive-near';
    assert.equal((await collect('2026-01-10', 'inactive-near')).status, 'succeeded');
    assert.equal((await publications()).value[0].verifiedGapPairs, 0);
    mode = 'conflicting';
    assert.equal((await collect('2026-01-10', 'conflict')).status, 'succeeded');
    const conflict = (await publications()).value[0];
    assert.equal(conflict.mealCount, 2);
    assert.equal(conflict.verifiedGapPairs, 0);
    f.database(`dsps/${dsp.id}/data/cortex/cortex.sqlite`, (db) => {
      assert.equal(
        (
          db
            .prepare(
              "SELECT count(*) n FROM meal_delivery_events WHERE publication_id=? AND event_id='task.1'",
            )
            .get(conflict.id) as any
        ).n,
        0,
      );
      assert.equal(
        (
          db
            .prepare(
              "SELECT count(*) n FROM meal_itineraries WHERE publication_id=? AND delivery_coverage='unavailable'",
            )
            .get(conflict.id) as any
        ).n,
        2,
      );
    });
  },
);
test(
  'Cortex waits for many routes of a day at once, and reads a finished day once',
  { skip: native, timeout: 240000 },
  async (t) => {
    // Days of one, two and 25 routes. On the busy day a rescue route joins after the
    // first list is read, and a driver ends a meal while the day is read.
    const sizes: Record<string, number> = { '2026-01-12': 1, '2026-01-13': 2, '2026-01-14': 25 };
    const busy = '2026-01-14';
    const swipe = `itinerary-${busy}-7`;
    const lists: Record<string, number> = {};
    // Itinerary responses by route, those the application fetched other than when its API
    // action was asked by day, route pages loaded by day, and responses being answered at
    // once, most of all by day.
    const reads: Record<string, number> = {};
    const unasked: Record<string, number> = {};
    const pages: Record<string, number> = {};
    const peaks: Record<string, number> = {};
    // Responses held until every tab has asked: how soon a tab starts is the machine's
    // pace, not the collector's, so the peak never rests on a fixed delay.
    const held: Record<string, (() => void)[]> = {};
    const probed = new Set<string>();
    const expired = new Set<string>();
    const timers = new Set<NodeJS.Timeout>();
    const releaseDay = (date: string) => {
      probed.add(date);
      for (const release of held[date]?.splice(0) ?? []) release();
    };
    t.after(() => {
      for (const date of Object.keys(held)) releaseDay(date);
      for (const timer of timers) clearTimeout(timer);
    });
    // The collection waits for as many routes at once as the account's gate admits: four.
    const atOnce = (routes: number) => Math.min(4, routes);
    let active = 0;
    let swiped = false;
    const route = (date: string, n: number) => {
      const on = Date.parse(`${date}T20:00:00Z`) + n * 60000;
      const ended = `itinerary-${date}-${n}` !== swipe || swiped;
      return {
        itineraryId: `itinerary-${date}-${n}`,
        transporterId: `driver-${date}-${n}`,
        routeCode: `CX${n}`,
        companyId: 'provider-1',
        executionStatus: 'COMPLETE',
        stopProgress: { total: 1, completed: 1 },
        breaks: [
          {
            punchId: `punch-${n}`,
            breakId: `meal-${n}`,
            type: 'MEAL',
            state: ended ? 'OFF' : 'ON',
            timeStampOn: on,
            timeStampOff: ended ? on + 1800000 : null,
            sequenceNumber: 1,
          },
        ],
      };
    };
    const routes = (date: string) =>
      Array.from({ length: sizes[date]! + (date === busy && lists[date]! > 1 ? 1 : 0) }, (_, i) =>
        route(date, i + 1),
      );
    const { f, dsp, owner, collect } = await site(t, async (url) => {
      if (url.pathname.startsWith(itineraryApi)) {
        const id = url.searchParams.get('itineraryId')!;
        const date = id.slice('itinerary-'.length, 'itinerary-'.length + 10);
        reads[id] = (reads[id] || 0) + 1;
        if (!url.searchParams.get('fixtureAsked')) unasked[date] = (unasked[date] ?? 0) + 1;
        if (id === swipe) swiped = true;
        peaks[date] = Math.max(peaks[date] ?? 0, ++active);
        // Hold the initial requests until the test observes the lane count. Bulk
        // completeness reads need no artificial delay after that overlap probe.
        if (!probed.has(date))
          await new Promise<void>((resolve) => {
            const release = () => {
              clearTimeout(timer);
              timers.delete(timer);
              resolve();
            };
            const timer = setTimeout(() => {
              expired.add(date);
              release();
            }, 15000);
            timers.add(timer);
            (held[date] ??= []).push(release);
          });
        active--;
        const c = routes(date).find((r) => r.itineraryId === id)!;
        const meal = c.breaks[0]!;
        return {
          json: {
            itineraryDetails: {
              ...c,
              localDate: date.split('-').map(Number),
              serviceAreaId: 'area-1',
              unknownStops: [],
              inactiveTasks: [],
              stops: [
                {
                  tasks: [
                    delivered(`before-${id}`, meal.timeStampOn - 60000),
                    delivered(`after-${id}`, meal.timeStampOn + 1860000),
                  ],
                },
              ],
            },
          },
        };
      }
      if (url.pathname === summariesApi)
        return { json: listResponse(routes(url.searchParams.get('localDate')!)) };
      const date = url.searchParams.get('selectedDay')!;
      if (url.pathname.includes('/documentType/')) pages[date] = (pages[date] ?? 0) + 1;
      else lists[date] = (lists[date] ?? 0) + 1;
      return { html: executionPage() };
    });
    for (const [date, size] of Object.entries(sizes)) {
      const collecting = collect(date, `every-route-${date}`, 90000);
      void collecting.catch(() => {});
      try {
        await until(async () => (held[date]?.length ?? 0) >= atOnce(size), 30000);
        // A real core round trip while the provider reads are held also proves
        // that collection leaves the API responsive.
        assert.equal((await owner.get('/api/platform/health')).status, 200);
        assert(!expired.has(date), `${date}: health responds before held reads expire`);
        assert.equal(active, atOnce(size), `${date}: reads remain held during health`);
        assert.equal(peaks[date], atOnce(size));
      } finally {
        releaseDay(date);
      }
      const job = await collecting;
      assert.equal(job.status, 'succeeded', JSON.stringify(job));
      const count = size + (date === busy ? 1 : 0);
      const published = (await owner.get(`/api/dsp/cortex/meal-breaks?date=${date}`)).value;
      assert.equal(published[0].itineraryCount, count, `${date}: every route`);
      assert.equal(published[0].mealCount, count);
      assert.equal(published[0].verifiedGapPairs, count, `${date}: each meal keeps both gaps`);
      const read = Object.keys(reads).filter((id) => id.includes(date));
      assert.equal(read.length, count, `${date}: every route's itinerary was read`);
      assert.equal(peaks[date], atOnce(count), `${date}: as many at once as the gate admits`);
      assert.equal(pages[date] ?? 0, 0, `${date}: no route's page is loaded`);
      assert.equal(unasked[date] ?? 0, 0, `${date}: each route is asked of the application`);
      // A finished day changes no more: unless a route changed while it was read, its list
      // is not read again to confirm it.
      if (date !== busy) assert.equal(lists[date], 1, `${date}: listed once`);
      f.database(`dsps/${dsp.id}/data/cortex/cortex.sqlite`, (db) => {
        const rows = db
          .prepare(
            `SELECT i.transporter_id driver,r.started_at,r.ended_at,r.last_delivery_at,r.first_delivery_at
               FROM meal_itineraries i JOIN meal_records r USING(publication_id,itinerary_id)
              WHERE i.publication_id=? ORDER BY i.itinerary_id`,
          )
          .all(published[0].id) as any[];
        assert.deepEqual(
          rows.map((r) => r.driver).sort(),
          Array.from({ length: count }, (_, i) => `driver-${date}-${i + 1}`).sort(),
        );
        for (const r of rows) {
          const on = Date.parse(r.started_at);
          assert.equal(Date.parse(r.ended_at), on + 1800000, r.driver);
          assert.equal(Date.parse(r.last_delivery_at), on - 60000, r.driver);
          assert.equal(Date.parse(r.first_delivery_at), on + 1860000, r.driver);
        }
      });
      // Collected again, every finished route Timecard holds stands as it was.
      const before = { ...reads };
      const again = await collect(date, `again-${date}`, 90000);
      assert.equal(again.status, 'succeeded', JSON.stringify(again));
      assert.deepEqual(reads, before, `${date}: no route is read again`);
      const republished = (await owner.get(`/api/dsp/cortex/meal-breaks?date=${date}`)).value;
      assert.notEqual(republished[0].id, published[0].id);
      f.database(`dsps/${dsp.id}/data/cortex/cortex.sqlite`, (db) => {
        const records = (publication: string) =>
          db
            .prepare(
              `SELECT r.itinerary_id,r.meal_id,r.last_delivery_at,r.started_at,r.ended_at,
                      r.first_delivery_at,r.before_status,r.after_status,
                      t.last_delivery_stop,t.first_delivery_stop
                 FROM meal_records r LEFT JOIN meal_stops t USING(publication_id,itinerary_id,meal_id)
                WHERE r.publication_id=? ORDER BY r.itinerary_id,r.meal_id`,
            )
            .all(publication)
            .map((r) => ({ ...(r as object) }));
        assert.deepEqual(records(republished[0].id), records(published[0].id), date);
      });
    }
    assert.equal(reads[swipe], 2, 'The meal that ended while the day was read is read again');
    assert.equal(reads[`itinerary-${busy}-26`], 1, 'The rescue route is read once');
  },
);
test(
  "Cortex reads a route the application doesn't answer from its page",
  { skip: native, timeout: 180000 },
  async (t) => {
    // On the first day the application has no store to ask, so it is moved to the route;
    // the route's first two itinerary requests fail, and the page it is then read from
    // first shows another route. On the second the application ignores asks for the
    // route.
    const failing = 'itinerary-2026-01-15-1';
    const still = 'itinerary-2026-01-16-1';
    const requests: Record<string, number> = {};
    const asked: Record<string, number> = {};
    const pages: Record<string, number> = {};
    // Each route's id names its day.
    const day = (id: string) => id.slice('itinerary-'.length, 'itinerary-'.length + 10);
    const route = (id: string) => {
      const on = Date.parse(`${day(id)}T20:00:00Z`);
      return {
        itineraryId: id,
        transporterId: id.replace('itinerary', 'driver'),
        routeCode: 'CX1',
        companyId: 'provider-1',
        executionStatus: 'COMPLETE',
        stopProgress: { total: 1, completed: 1 },
        breaks: [
          {
            punchId: 'punch-1',
            breakId: 'meal-1',
            type: 'MEAL',
            state: 'OFF',
            timeStampOn: on,
            timeStampOff: on + 1800000,
            sequenceNumber: 1,
          },
        ],
      };
    };
    const { f, dsp, collect, owner, ignored } = await site(t, async (url) => {
      if (url.pathname.startsWith(itineraryApi)) {
        const id = url.searchParams.get('itineraryId')!;
        requests[id] = (requests[id] ?? 0) + 1;
        if (url.searchParams.get('fixtureAsked')) asked[id] = (asked[id] ?? 0) + 1;
        if (id === failing && requests[id]! <= 2) return { status: 500 };
        const c = route(id);
        const on = c.breaks[0]!.timeStampOn;
        return {
          json: {
            itineraryDetails: {
              ...c,
              localDate: day(id).split('-').map(Number),
              serviceAreaId: 'area-1',
              unknownStops: [],
              inactiveTasks: [],
              stops: [
                {
                  tasks: [delivered('before', on - 60000), delivered('after', on + 1860000)],
                },
              ],
            },
          },
        };
      }
      if (url.pathname === summariesApi) {
        const date = url.searchParams.get('localDate')!;
        return { json: listResponse([route(date === '2026-01-15' ? failing : still)]) };
      }
      const date = url.searchParams.get('selectedDay')!;
      const id = date === '2026-01-15' ? failing : still;
      const quirks: Quirks = date === '2026-01-15' ? { storeless: true } : { still: [still] };
      if (url.pathname.includes('/documentType/')) {
        pages[id] = (pages[id] ?? 0) + 1;
        if (id === failing && pages[id] === 2) quirks.show = 'itinerary-2026-01-15-9';
      }
      return { html: executionPage(quirks) };
    });
    for (const date of ['2026-01-15', '2026-01-16']) {
      const job = await collect(date, `unanswered-${date}`, 90000);
      assert.equal(job.status, 'succeeded', JSON.stringify(job));
      const published = (await owner.get(`/api/dsp/cortex/meal-breaks?date=${date}`)).value;
      assert.equal(published[0].verifiedGapPairs, 1, date);
      f.database(`dsps/${dsp.id}/data/cortex/cortex.sqlite`, (db) => {
        const record = db
          .prepare(
            'SELECT last_delivery_at,started_at,ended_at,first_delivery_at FROM meal_records WHERE publication_id=?',
          )
          .get(published[0].id);
        assert.deepEqual(
          { ...(record as object) },
          {
            last_delivery_at: `${date}T19:59:00.000Z`,
            started_at: `${date}T20:00:00.000Z`,
            ended_at: `${date}T20:30:00.000Z`,
            first_delivery_at: `${date}T20:31:00.000Z`,
          },
        );
      });
    }
    // Failed in the moved application and in its own loaded page, the route was read
    // from a page of its own, which was loaded again once it showed another route.
    assert.equal(requests[failing], 3);
    assert.equal(requests['itinerary-2026-01-15-9'], 1);
    assert.equal(pages[failing], 3);
    // Unanswered by the application it was asked of, the route was read from its loaded
    // page.
    assert.deepEqual(ignored, { [still]: 1 });
    assert.equal(requests[still], 1);
    assert.equal(pages[still], 1);
    assert.deepEqual(asked, {});
  },
);
test(
  "Cortex asks a throttled route again, and none once it asks for a person, never loading a route's page",
  { skip: native, timeout: 180000 },
  async (t) => {
    // Cortex throttles the first request for two of the day's five routes, and asks for a person
    // before any the next time, while they are still out.
    let person = false;
    const date = '2026-01-20';
    const ids = [1, 2, 3, 4, 5].map((n) => `itinerary-${date}-${n}`);
    const throttled = [ids[1]!, ids[3]!];
    const requests: Record<string, number> = {};
    let pages = 0;
    const on = Date.parse(`${date}T20:00:00Z`);
    const route = (id: string) => ({
      itineraryId: id,
      transporterId: id.replace('itinerary', 'driver'),
      routeCode: `CX${id.at(-1)}`,
      companyId: 'provider-1',
      executionStatus: person ? 'IN_PROGRESS' : 'COMPLETE',
      stopProgress: { total: 1, completed: 1 },
      breaks: [
        {
          punchId: 'punch-1',
          breakId: 'meal-1',
          type: 'MEAL',
          state: 'OFF',
          timeStampOn: on,
          timeStampOff: on + 1800000,
          sequenceNumber: 1,
        },
      ],
    });
    const { collect, owner } = await site(t, async (url) => {
      if (url.pathname.startsWith(itineraryApi)) {
        const id = url.searchParams.get('itineraryId')!;
        if (person) return { status: 428 };
        requests[id] = (requests[id] ?? 0) + 1;
        if (throttled.includes(id) && requests[id] === 1) return { status: 429 };
        return {
          json: {
            itineraryDetails: {
              ...route(id),
              localDate: date.split('-').map(Number),
              serviceAreaId: 'area-1',
              unknownStops: [],
              inactiveTasks: [],
              stops: [
                { tasks: [delivered('before', on - 60000), delivered('after', on + 1860000)] },
              ],
            },
          },
        };
      }
      if (url.pathname === summariesApi) return { json: listResponse(ids.map(route)) };
      if (url.pathname.includes('/documentType/')) pages++;
      return { html: executionPage({}) };
    });
    const job = await collect(date, `throttled-${date}`, 120000);
    assert.equal(job.status, 'succeeded', JSON.stringify(job));
    const published = (await owner.get(`/api/dsp/cortex/meal-breaks?date=${date}`)).value;
    assert.equal(published[0].itineraryCount, 5);
    assert.equal(published[0].verifiedGapPairs, 5);
    // Each throttled route was asked once more, the others once, and no route's page loaded.
    assert.deepEqual(
      requests,
      Object.fromEntries(ids.map((id) => [id, throttled.includes(id) ? 2 : 1])),
    );
    assert.equal(pages, 0);
    person = true;
    const ended = await collect(date, `person-${date}`, 120000);
    assert.equal(ended.error, 'captcha_required', JSON.stringify(ended));
    assert.equal(pages, 0);
  },
);
test(
  "Cortex reads a day's meals with no page when the list's page gives it a key",
  { skip: native, timeout: 180000 },
  async (t) => {
    // A finished day of three routes: one whose meal its deliveries bound, one whose
    // deliveries can't bound its meal, and one without a meal.
    const date = '2026-01-21';
    const on = Date.parse(`${date}T20:00:00Z`);
    const id = (n: number) => `itinerary-${date}-${n}`;
    const requests: Record<string, number> = {};
    let pages = 0;
    const route = (n: number) => ({
      itineraryId: id(n),
      transporterId: `driver-${date}-${n}`,
      routeCode: `CX${n}`,
      companyId: 'provider-1',
      executionStatus: 'COMPLETE',
      stopProgress: { total: 1, completed: 1 },
      breaks:
        n === 3
          ? []
          : [
              {
                punchId: 'punch-1',
                breakId: 'meal-1',
                type: 'MEAL',
                state: 'OFF',
                timeStampOn: on,
                timeStampOff: on + 1800000,
                sequenceNumber: 1,
              },
            ],
    });
    const { collect, owner } = await site(
      t,
      async (url) => {
        if (url.pathname.startsWith(itineraryApi)) {
          const asked = url.searchParams.get('itineraryId')!;
          requests[asked] = (requests[asked] ?? 0) + 1;
          const n = Number(asked.at(-1));
          return {
            json: {
              itineraryDetails: {
                ...route(n),
                localDate: date.split('-').map(Number),
                serviceAreaId: 'area-1',
                unknownStops: [],
                inactiveTasks: [],
                // The second route's deliveries disagree with each other, so its meal
                // keeps no gaps.
                stops: [
                  {
                    tasks: [
                      delivered('before', on - 60000),
                      delivered(n === 2 ? 'before' : 'after', on + 1860000),
                    ],
                  },
                ],
              },
            },
          };
        }
        if (url.pathname === summariesApi) return { json: listResponse([1, 2, 3].map(route)) };
        pages++;
        return { html: executionPage({}) };
      },
      true,
    );
    const job = await collect(date, `native-${date}`, 120000);
    assert.equal(job.status, 'succeeded', JSON.stringify(job));
    const published = (await owner.get(`/api/dsp/cortex/meal-breaks?date=${date}`)).value;
    assert.equal(published[0].itineraryCount, 3);
    assert.equal(published[0].mealCount, 2);
    assert.equal(published[0].verifiedGapPairs, 1);
    // Only the routes with a meal had their itinerary asked for, once each, and the
    // browser loaded neither the list nor a route.
    assert.deepEqual(requests, { [id(1)]: 1, [id(2)]: 1 });
    assert.equal(pages, 0);
  },
);
