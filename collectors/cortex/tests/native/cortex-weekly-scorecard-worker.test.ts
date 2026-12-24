import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import type { AddressInfo } from 'node:net';
import { jobSucceeded } from '../../../../core/collection/tests/support/collect.js';
import { fixture, until } from '../../../../core/shell/tests/support/support.js';
import { fileContainsAny } from '../../../../core/shell/tests/support/files.js';
import { connectCortex } from '../support/connect.js';

// What only the collected rows carry, so any copy of them outside the databases shows.
const MARKERS = ['TBA-SCORECARD-MARKER-1', 'WeeklyScorecard Marker Driver', 'QUALITY-MARKER-NOTE'];
const DAILY_MARKERS = ['TBA-DAILY-MARKER-1', 'DailyPerformance Marker Driver', 'DAILY-MARKER-NOTE'];
// The Saturday that ends each week, as daily datasets name the week they ask for.
const SATURDAYS: Record<string, string> = {
  '2026-08-29': '2026-W35',
  '2026-09-05': '2026-W36',
  '2026-09-12': '2026-W37',
  '2026-09-19': '2026-W38',
};

// The real Rust driver against a staged multi-provider Cortex. Provider discovery binds
// the tenant to its company before the overview is opened; stored addresses are reused
// only inside that scope; when the API moves, a job finds it again; a refused dataset
// fails the attempt for a retry; jobs start from the session a sign-in saved with no browser,
// start one where a page is needed, forget it with new credentials, and sign in again once it
// ends; and nothing collected is left outside the databases. The server runs one browser: while
// another DSP's has its place, a job that needs none goes ahead, and one that needs a page waits
// for the place in the attempt it is on.
test(
  'Cortex BrowserOS collects scorecard weeks at the stored API address from the saved session, finds the address again when it moves, and leaves nothing outside the databases',
  { skip: process.env.DISPATCH_TEST_NATIVE !== '1', timeout: 300000 },
  async (t) => {
    let version = 'v1';
    const requests: URL[] = [];
    const seen = {
      discovery: 0,
      overview: 0,
      foreignApi: 0,
      dailyActive: 0,
      dailyPeak: 0,
      landing: 0,
      signIns: 0,
      companies: 0,
    };
    // Each sign-in's session: an earlier one's cookies no longer sign anything in.
    let generation = 1;
    // The next weekly quality read names another station, once.
    let foreignOnce = false;
    // The day has no routes yet, and Cortex names no company on its page.
    let unplanned = false;
    // Weeks 38 and 36 are posted, 37 is not, and 35's returns are refused.
    const rows = (dataSetId: string, week: string): object[] => {
      if (week === '2026-W37') return [];
      switch (dataSetId) {
        case 'dsp_station_weekly_quality':
          return [
            {
              dsp_code: 'NLL',
              station_code: 'TST1',
              data_date: week,
              dsp_final_score: 91,
              note: MARKERS[2],
            },
          ];
        case 'da_dsp_weekly_rts_deep_dive':
          return week === '2026-W38'
            ? [
                {
                  transporter_id: 'driver-1',
                  tracking_id: MARKERS[0],
                  data_date: week,
                  impacting_dcr: 'Y',
                  rts_reason_code: 'BUSINESS CLOSED',
                },
                {
                  transporter_id: 'driver-2',
                  tracking_id: 'TBA2',
                  data_date: week,
                  impacting_dcr: 'N',
                  rts_reason_code: 'CUSTOMER UNAVAILABLE',
                },
              ]
            : [];
        case 'da_dsp_station_weekly_performance':
          return [
            {
              transporter_id: 'driver-1',
              da_name: MARKERS[1],
              data_date: week,
              da_overall_score: week === '2026-W38' ? 95 : 90,
            },
          ];
        case 'da_dsp_daily_psb_stop':
          return [];
        default:
          return [{ dsp_code: 'NLL', data_date: week }];
      }
    };
    const server = http.createServer(async (req, res) => {
      const url = new URL(req.url!, 'http://fixture.test');
      const authenticated =
        req.headers.cookie?.includes('authenticated=yes') &&
        req.headers.cookie?.includes(`generation=g${generation}x`);
      const html = (body: string) => {
        res.setHeader('content-type', 'text/html');
        res.end(`<html><head><title>DSP Console</title></head><body>${body}</body></html>`);
      };
      const redirect = (path: string) => {
        res.writeHead(302, { location: path });
        res.end();
      };
      // A browser that rendered the console says so; the session check's own read of the
      // page runs no script.
      if (url.pathname === '/landed') {
        seen.landing++;
        res.writeHead(204);
        return res.end();
      }
      if (url.pathname === '/dspconsolev2') {
        if (authenticated)
          return html(
            '<nav><a href="/scheduling/calendar-view/week">Weekly schedule</a></nav><a href="/ap/signin">Sign out</a><script>fetch("/landed")</script>',
          );
        return redirect('/ap/signin');
      }
      let body = '';
      for await (const chunk of req) body += chunk;
      const fields = new URLSearchParams(body);
      if (url.pathname === '/ap/signin')
        return html(
          '<form action="/ap/password" method="post"><input id="ap_email" name="email"><button type="submit" id="continue">Continue</button></form>',
        );
      if (url.pathname === '/ap/password')
        return html(
          '<form action="/ap/submit" method="post"><input id="ap_password" type="password" name="password"><button type="submit" id="signInSubmit">Sign in</button></form>',
        );
      if (url.pathname === '/ap/submit') {
        assert.equal(fields.get('password'), 'fixture-password');
        seen.signIns++;
        res.setHeader('set-cookie', [
          'authenticated=yes; Path=/; Max-Age=3600',
          `generation=g${generation}x; Path=/; Max-Age=3600`,
        ]);
        return redirect('/dspconsolev2');
      }
      // The companies the account sees, which only a signed-in session is answered.
      if (url.pathname === '/workforce/listCompanies') {
        seen.companies++;
        if (!authenticated) {
          res.writeHead(401);
          return res.end();
        }
        res.setHeader('content-type', 'application/json');
        return res.end(JSON.stringify({ records: [{ companyId: 'company-1', shortCode: 'NLL' }] }));
      }
      if (url.pathname === '/operations/execution/itineraries') {
        if (!authenticated) return redirect('/ap/signin');
        seen.discovery++;
        const selectedDay = url.searchParams.get('selectedDay');
        return html(`<main id="root"></main><script>
          document.querySelector('#root').__reactFiber$fixture={memoizedProps:{
            selectedStation:{serviceAreaID:'area-1',defaultStationCode:'TST1',timeZone:'America/Los_Angeles'},
            providerFilterOptions:${JSON.stringify([
              ...(unplanned
                ? []
                : [
                    { value: 'company-foreign', label: 'Other Delivery' },
                    { value: 'company-1', label: 'Northline Logistics' },
                  ]),
              { value: 'ALL_DRIVERS', label: 'All drivers' },
            ])},
            serviceAreaId:'area-1',selectedDay:${JSON.stringify(selectedDay)},
            isLoadingSummaries:false,allItinerarySummaries:[],transporterSummary:{}
          },return:null};
        </script>`);
      }
      if (url.pathname === '/performance') {
        if (!authenticated) return redirect('/ap/signin');
        // The account's default is another DSP at the same station. Only an explicit
        // company choice reaches Northline's API identity.
        const station = url.searchParams.get('station');
        const company = url.searchParams.get('companyId');
        if (!station || !company) {
          return redirect(
            `/performance?pageId=dsp_dashboard_overview&station=TST1&companyId=company-foreign&tabId=overview-dsp-weekly-tab&timeFrame=Weekly&to=2026-W38`,
          );
        }
        seen.overview++;
        const code = company === 'company-1' ? 'NLL' : 'FOREIGN';
        return html(
          // A sibling request still exercises draining paused events after discovery.
          `<main>Overview</main><script>for(let i=0;i<2;i++) fetch('/performance/api/${version}/getData?dataSetId=dsp_station_weekly_quality&dsp=${code}&from=2026-W38&station=${station}&timeFrame=Weekly&to=2026-W38',{credentials:'include'});</script>`,
        );
      }
      const api = url.pathname.match(/^\/performance\/api\/([^/]+)\/getData$/);
      if (api) {
        if (!authenticated) {
          res.writeHead(401);
          return res.end();
        }
        // An address Cortex no longer serves answers as an unknown page does.
        if (api[1] !== version) {
          res.writeHead(404, { 'content-type': 'text/html' });
          return res.end('<html>Not found</html>');
        }
        requests.push(url);
        if (url.searchParams.get('dsp') === 'FOREIGN') seen.foreignApi++;
        const dataSetId = url.searchParams.get('dataSetId')!;
        const to = url.searchParams.get('to')!;
        const week = url.searchParams.get('timeFrame') === 'Weekly' ? to : (SATURDAYS[to] ?? '');
        // Daily performance's days are in October; a week's daily datasets, in its own days.
        const from = url.searchParams.get('from')!;
        const daily = url.searchParams.get('timeFrame') === 'Daily' && /^2026-10-/.test(to);
        if (daily) {
          assert.match(from, /^2026-10-0[3-7]$/);
          assert.match(to, /^2026-10-0[3-7]$/);
          assert.ok(from <= to);
          assert.equal(url.searchParams.get('dsp'), 'NLL');
          if (dataSetId.endsWith('_thresholds')) {
            assert.equal(url.searchParams.get('station'), null);
            assert.equal(url.searchParams.get('program'), 'AMZL');
          } else assert.equal(url.searchParams.get('station'), 'TST1');
          seen.dailyActive++;
          seen.dailyPeak = Math.max(seen.dailyPeak, seen.dailyActive);
          await new Promise((resolve) => setTimeout(resolve, 50));
          seen.dailyActive--;
          res.setHeader('content-type', 'application/json;charset=UTF-8');
          const empty = dataSetId.includes('lmcx') || dataSetId.endsWith('_thresholds');
          // A row for each day of the range, naming its day.
          const days: string[] = [];
          const day = new Date(`${from}T00:00:00Z`);
          while (day <= new Date(`${to}T00:00:00Z`)) {
            days.push(day.toISOString().slice(0, 10));
            day.setUTCDate(day.getUTCDate() + 1);
          }
          return res.end(
            JSON.stringify({
              tableData: {
                [dataSetId]: {
                  rows: empty
                    ? []
                    : days.map((day) =>
                        JSON.stringify({
                          data_date: day,
                          company_id: 'company-1',
                          dsp_code: 'NLL',
                          station_code: 'TST1',
                          transporter_id: dataSetId.startsWith('da_') ? 'driver-daily' : undefined,
                          da_name: dataSetId.startsWith('da_') ? DAILY_MARKERS[1] : undefined,
                          delivered: 123,
                          tracking_id: DAILY_MARKERS[0],
                          note: DAILY_MARKERS[2],
                        }),
                      ),
                },
              },
            }),
          );
        }
        // Refused in a way no page can answer either: the attempt fails for a retry.
        if (week === '2026-W35' && dataSetId === 'da_dsp_weekly_rts_deep_dive') {
          res.writeHead(404);
          return res.end();
        }
        res.setHeader('content-type', 'application/json;charset=UTF-8');
        return res.end(
          JSON.stringify({
            tableData: {
              [dataSetId]: {
                rows: (foreignOnce && dataSetId === 'dsp_station_weekly_quality'
                  ? ((foreignOnce = false),
                    rows(dataSetId, week).map((r) => ({ ...r, station_code: 'TST9' })))
                  : rows(dataSetId, week)
                ).map((r) => JSON.stringify(r)),
              },
            },
          }),
        );
      }
      res.writeHead(404);
      res.end();
    });
    await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
    t.after(async () => {
      server.closeAllConnections();
      await new Promise<void>((resolve) => server.close(() => resolve()));
    });
    const f = await fixture({
      env: {
        DISPATCH_FIXTURE_PROVIDER_URL: `http://fixture.dispatch.invalid:${(server.address() as AddressInfo).port}`,
        DISPATCH_BWRAP_EXECUTABLE:
          process.env.DISPATCH_BWRAP_EXECUTABLE ?? '/usr/local/libexec/dispatch-dev/bwrap',
        DISPATCH_BROWSER_CAPACITY: '1',
      },
    });
    t.after(f.close);
    const owner = await f.client();
    const dsp = await connectCortex(owner, 'America/Los_Angeles');
    const job = async (id: string) =>
      (await owner.read('/api/dsp/weekly-scorecard/jobs')).find((j: any) => j.id === id);
    const queue = async (requestId: string, week: string): Promise<string> => {
      const queued = await owner.post('/api/dsp/weekly-scorecard/collect', { requestId, week });
      assert.equal(queued.status, 202, queued.body);
      return queued.value.id;
    };
    const collected = async (id: string) => {
      await until(async () => {
        const current = await job(id);
        assert.notEqual(current.status, 'failed', JSON.stringify(current));
        return current.status === 'succeeded';
      }, 120000);
      return id;
    };
    const collect = async (requestId: string, week: string) =>
      collected(await queue(requestId, week));
    const stored = () =>
      f.database(`dsps/${dsp.id}/data/weekly_scorecard/weekly_scorecard.sqlite`, (db) => ({
        publications: db
          .prepare(
            'SELECT job_id,week,company_id,active FROM weekly_scorecard_publications ORDER BY rowid',
          )
          .all()
          .map((r) => ({ ...r })),
        urls: db
          .prepare(
            "SELECT p.week,s.url FROM weekly_scorecard_sources s JOIN weekly_scorecard_publications p ON p.id=s.publication_id WHERE s.dataset='dsp_station_weekly_quality' ORDER BY p.rowid",
          )
          .all()
          .map((r) => ({ ...r }) as { week: string; url: string }),
        returns: db
          .prepare(
            "SELECT tracking_id,impact,json_extract(row,'$.rts_reason_code') reason FROM returns_to_station ORDER BY rowid",
          )
          .all()
          .map((r) => ({ ...r })),
      }));

    // The first job has no stored address: the overview page names the API.
    const first = await collect('week-38', '2026-W38');
    const overviews = seen.overview;
    assert.ok(overviews > 0);
    assert.ok(seen.discovery > 0);
    assert.equal(seen.foreignApi, 0);
    const weeks = (await owner.get('/api/dsp/weekly-scorecard/weeks')).value;
    const posted = weeks.weeks.find((w: any) => w.week === '2026-W38');
    assert.equal(posted.posted, true);
    assert.equal(posted.publication.dspCode, 'NLL');
    assert.equal(posted.publication.rowCount, 14);
    const read = new Map(requests.map((u) => [u.searchParams.get('dataSetId')!, u]));
    assert.equal(read.size, 14, [...read.keys()].join(','));
    for (const u of read.values()) {
      assert.equal(u.searchParams.get('dsp'), 'NLL');
      assert.equal(u.searchParams.get('station'), 'TST1');
    }
    assert.equal(
      read.get('da_dsp_station_weekly_performance')!.searchParams.get('program'),
      'AMZL',
    );
    assert.equal(read.get('da_dsp_daily_psb_stop')!.searchParams.get('from'), '2026-09-13');
    assert.equal(read.get('da_dsp_daily_psb_stop')!.searchParams.get('to'), '2026-09-19');
    assert.deepEqual(stored().publications, [
      { job_id: first, week: '2026-W38', company_id: 'company-1', active: 1 },
    ]);
    assert.deepEqual(stored().returns, [
      { tracking_id: MARKERS[0], impact: 1, reason: 'BUSINESS CLOSED' },
      { tracking_id: 'TBA2', impact: 0, reason: 'CUSTOMER UNAVAILABLE' },
    ]);

    // Another DSP signs in, and its browser keeps the server's one place from here on.
    const other = await f.client();
    await other.select(other.session.dsps.find((d: any) => d.name === 'Summit Delivery').id);
    const landed = seen.landing;
    const signedIn = await other.post('/api/dsp/connections/cortex', {
      username: 'fixture@example.test',
      password: 'fixture-password',
    });
    assert.equal(signedIn.value.status, 'ready', signedIn.body);
    await until(async () => seen.landing > landed);

    // The next jobs read at the stored address, for the station's scope discovery kept,
    // without discovery or the overview: a week not posted yet is noted, a posted one
    // published. Each job starts from the session the sign-in saved, with no browser: one
    // check of the company list, then no landing page and no sign-in.
    requests.length = 0;
    const session = { ...seen };
    await collect('week-37', '2026-W37');
    const posted36 = await collect('week-36', '2026-W36');
    assert.ok(session.landing > 0, 'The sign-in on the page rendered the console');
    assert.equal(seen.companies, session.companies + 2);
    assert.equal(seen.landing, session.landing);
    assert.equal(seen.signIns, session.signIns);
    assert.equal(seen.discovery, session.discovery);
    assert.equal(seen.overview, overviews);
    assert.equal(requests.length, 14 * 2);
    assert.ok(requests.every((u) => u.pathname === '/performance/api/v1/getData'));
    const after = (await owner.get('/api/dsp/weekly-scorecard/weeks')).value.weeks;
    assert.equal(after.find((w: any) => w.week === '2026-W37').posted, false);
    const w36 = after.find((w: any) => w.week === '2026-W36');
    assert.equal(w36.posted, true);
    assert.equal(
      w36.publication.datasets.find((d: any) => d.table === 'driver_weekly_scorecards').rows,
      1,
    );
    assert.deepEqual(
      stored().publications.filter((p) => p.job_id === posted36),
      [{ job_id: posted36, week: '2026-W36', company_id: 'company-1', active: 1 }],
    );
    assert.equal((await job(posted36)).metrics.at(-1).rows, 12);
    assert.equal((await job(posted36)).metrics.at(-1).savedSession, 'browserless');
    assert.equal((await job(posted36)).metrics.at(-1).memorySamples, 0);

    // Cortex moves its API: nothing answers at the stored address, the page names the
    // new one, and the week is read there: the job's browser starts for the page, in the same
    // attempt, once the other DSP's browser closes.
    version = 'v2';
    const moved = await queue('week-38-again', '2026-W38');
    await until(async () => {
      const { status, message } = await job(moved);
      return status === 'running' && message === 'Waiting for a browser';
    }, 30000);
    await other.post('/api/dsp/connections/cortex/disable');
    await collected(moved);
    assert.ok(seen.overview > overviews);
    assert.match(stored().urls.at(-1)!.url, /\/performance\/api\/v2\/getData\?/);
    assert.equal((await job(moved)).metrics.length, 1);
    assert.equal((await job(moved)).metrics.at(-1).savedSession, 'page_needed');

    // A read naming another station than the kept scope's: the station is found again, and
    // the week read again for what discovery finds.
    foreignOnce = true;
    const kept = seen.discovery;
    const foreign = await collect('week-36-again', '2026-W36');
    assert.equal(foreignOnce, false);
    assert.ok(seen.discovery > kept);
    assert.equal((await job(foreign)).metrics.length, 1, 'found again within the attempt');
    assert.equal((await job(foreign)).metrics.at(-1).savedSession, 'page_needed');

    // A station found over a week ago is looked for again, and still read for where Cortex names
    // no company, as before a day's routes are planned.
    const known = path.join(f.root, `dsps/${dsp.id}/state/browsers/cortex-known.json`);
    const stations = JSON.parse(fs.readFileSync(known, 'utf8'));
    stations.stations.TST1.foundAt = 0;
    fs.writeFileSync(known, JSON.stringify(stations));
    unplanned = true;
    const outdated = seen.discovery;
    const early = await collect('week-38-early', '2026-W38');
    unplanned = false;
    assert.ok(seen.discovery > outdated);
    assert.equal((await job(early)).metrics.length, 1);

    // New credentials forget what discovery kept, and the session the old ones saved: the
    // next job finds the station again, going on in the browser the new sign-in left, as the
    // first job did.
    const resaved = await owner.post('/api/dsp/connections/cortex', {
      username: 'fixture@example.test',
      password: 'fixture-password',
    });
    assert.equal(resaved.value.status, 'ready', resaved.body);
    const forgotten = seen.discovery;
    const sessions = path.join(f.root, `dsps/${dsp.id}/state/browsers/cortex-session.enc`);
    const resavedSession = fs.readFileSync(sessions, 'utf8');
    const renewed = await collect('week-37-again', '2026-W37');
    assert.ok(seen.discovery > forgotten);
    assert.equal((await job(renewed)).metrics.at(-1).savedSession, undefined);
    // Kept encrypted: neither a cookie's name nor its value reads in the file.
    for (const needle of ['authenticated', `g${generation}x`])
      assert.equal(resavedSession.includes(needle), false, needle);

    // A dataset the API refuses has no other source: the attempt fails for a retry.
    const refused = await owner.post('/api/dsp/weekly-scorecard/collect', {
      requestId: 'week-35',
      week: '2026-W35',
    });
    await until(async () => {
      const current = await job(refused.value.id);
      return current.error === 'performance_api_unreadable';
    }, 120000);
    const retried = await job(refused.value.id);
    assert.equal(retried.status, 'queued');
    assert.equal(
      (await owner.post(`/api/dsp/weekly-scorecard/jobs/${refused.value.id}/cancel`, {})).status,
      200,
    );
    assert.equal(
      stored().publications.some((p) => p.week === '2026-W35'),
      false,
    );

    // The same connection and HTTP reader collect each date independently of weekly storage.
    // Amazon ended the saved session first: the first date's check is refused and its job
    // signs in on the page, once; the second date's starts from that new session.
    generation++;
    const expired = { ...seen };
    for (const date of ['2026-10-03', '2026-10-04']) {
      const daily = await owner.post('/api/dsp/daily-performance/collect', {
        requestId: `daily-${date}`,
        date,
      });
      assert.equal(daily.status, 202, daily.body);
      const id = daily.value[0].id;
      const finished = await jobSucceeded(owner, '/api/dsp/daily-performance/jobs', id, 120000);
      assert.equal(
        finished.metrics.at(-1).savedSession,
        date === '2026-10-03' ? 'refused' : 'browserless',
      );
      const captured = requests.filter(
        (url) => url.searchParams.get('from') === date && url.searchParams.get('to') === date,
      );
      assert.equal(captured.length, 22);
      assert.ok(captured.every((url) => url.searchParams.get('timeFrame') === 'Daily'));
      assert.equal(new Set(captured.map((url) => url.searchParams.get('dataSetId'))).size, 22);
    }
    // The refused check may end before its second request is answered.
    assert.ok(seen.companies >= expired.companies + 1);
    assert.equal(seen.signIns, expired.signIns + 1);
    assert.equal(seen.landing, expired.landing + 1);
    // The datasets are read side by side, no more at once than the account's gate admits.
    assert.ok(
      seen.dailyPeak > 1 && seen.dailyPeak <= 4,
      `Daily request concurrency: ${seen.dailyPeak}`,
    );
    // A range of days is one job: every dataset read once for the whole range, its rows
    // given back to their days, each day published.
    const range = await owner.post('/api/dsp/daily-performance/collect', {
      requestId: 'daily-range',
      from: '2026-10-05',
      to: '2026-10-07',
    });
    assert.equal(range.status, 202, range.body);
    assert.equal(range.value.length, 1);
    await jobSucceeded(owner, '/api/dsp/daily-performance/jobs', range.value[0].id, 120000);
    const ranged = requests.filter((url) => /^2026-10-0[5-7]$/.test(url.searchParams.get('to')!));
    assert.equal(ranged.length, 22);
    assert.ok(
      ranged.every(
        (url) =>
          url.searchParams.get('from') === '2026-10-05' &&
          url.searchParams.get('to') === '2026-10-07',
      ),
    );
    assert.equal(stored().publications.length, 5);
    const dailyDays = (await owner.read('/api/dsp/daily-performance')).days;
    assert.deepEqual(
      dailyDays.map((day: any) => day.date),
      ['2026-10-07', '2026-10-06', '2026-10-05', '2026-10-04', '2026-10-03'],
    );
    assert.ok(
      dailyDays.every(
        (day: any) =>
          day.datasets.find((dataset: any) => dataset.dataset === 'driver_quality').rows === 1,
      ),
    );
    assert.ok(dailyDays.every((day: any) => day.datasets.length === 22));

    // Everything collected lives in the scorecard database alone: no browser run is
    // left, and no other file holds any of it, in any encoding a browser stores text.
    const runs = path.join(f.root, 'data/preview/browser-runs');
    await until(async () => !fs.existsSync(runs) || fs.readdirSync(runs).length === 0, 30000);
    const database = path.join(
      f.root,
      `dsps/${dsp.id}/data/weekly_scorecard/weekly_scorecard.sqlite`,
    );
    const dailyDatabase = path.join(
      f.root,
      `dsps/${dsp.id}/data/daily_performance/daily_performance.sqlite`,
    );
    const held = [
      {
        database,
        needles: MARKERS.flatMap((m) => [Buffer.from(m, 'utf8'), Buffer.from(m, 'utf16le')]),
      },
      {
        database: dailyDatabase,
        needles: DAILY_MARKERS.flatMap((m) => [Buffer.from(m, 'utf8'), Buffer.from(m, 'utf16le')]),
      },
    ];
    const holding: string[] = [];
    const walk = (dir: string) => {
      for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
        const file = path.join(dir, entry.name);
        if (entry.isDirectory()) walk(file);
        else if (entry.isFile()) {
          for (const source of held) {
            if (!file.startsWith(source.database) && fileContainsAny(file, source.needles))
              holding.push(path.relative(f.root, file));
          }
        }
      }
    };
    walk(f.root);
    assert.deepEqual(holding, []);
  },
);
