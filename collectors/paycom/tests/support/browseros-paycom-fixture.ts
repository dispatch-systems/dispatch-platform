import http from 'node:http';
import type { AddressInfo } from 'node:net';
import { fixture } from '../../../../core/shell/tests/support/support.js';

export const credentials = {
  clientCode: 'fixture-client',
  username: 'fixture-user',
  password: 'fixture-password',
  securityAnswers: ['One', 'Two', '00 Three !', 'Four', ' Five? '],
};
const loginPath = '/v4/cl/cl-login.php',
  actionPath = '/v4/cl/cl-loginproc.php';
const pinPath = '/v4/cl/web.php/security/security-question/login';
const landing = '/v4/cl/web.php/client-landing/arc';
const login = `<form method="post" action="${actionPath}"><input name="clientcode"><input name="username"><input type="password" name="password"><button>Log in</button></form>`;
const pins = `<form method="post" action="${pinPath}"><label for="first">PIN 3</label><input id="first" name="firstSecurityQuestion" type="password"><label for="second">PIN 5</label><input id="second" name="secondSecurityQuestion" type="password"><input name="firstIndex" type="hidden" value="3"><input name="secondIndex" type="hidden" value="5"><button name="continue" type="submit">Continue</button></form>`;
const challenge = `<iframe style="position:absolute;left:500px;top:200px;width:200px;height:100px" src="/captcha/frame"></iframe><button type="button" id="solveCaptcha" style="position:absolute;left:500px;top:350px;width:140px;height:40px" onclick="document.querySelector('iframe').remove();window.fixtureSolved=true;document.cookie='fixture_captcha=solved; Path=/';this.remove()">Solve fixture</button>`;
const profilePath = '/v4/cl/web.php/two-factor/react/index/preferences/campaign';
const warning =
  'You will no longer be prompted at login to verify your info this month. You will continue to use security questions to access your account. You may verify your information at any time from your contact information page.';
const profile = `<h1>Setup Your Security Profile</h1><p>Verify your contact information</p>
<input name="cell-number"><button>Verify</button><input name="email"><button>Verify</button><input name="work-number"><button>Verify</button>
<button id="notnow" onclick="document.querySelector('#warning').hidden=false">Not Now</button>
<button onclick="if(window.confirmed){document.cookie='profile_done=true; Path=/';location.href='${landing}'}">Continue</button>
<div id="warning" hidden><p>Warning</p><p>${warning}</p><button></button><button>Cancel</button><button onclick="window.confirmed=true;this.parentElement.remove()">Continue</button></div>`;
const authenticated = '<a id="mainMenuLink">Menu</a><a id="clientLogout">Log out</a>';
const headers = [
  'date',
  'paycode',
  'i1',
  'allocation1',
  'o1',
  'i2',
  'allocation2',
  'o2',
  'hours',
  'total_hours',
  'amount',
  'exception-points',
  'waiver',
  'comment',
  'missing-punch',
  'delete',
];
/** The day the platform takes as today, whatever the date: in the Oct 4–17 period. */
const today = '2026-10-14';
// Its pay periods follow the demo's cycle (Sep 6–19, every two weeks), so a period collected is
// never older than the seeded DSPs' demo one, and replaces its roster whichever week it is.
const requestBody = {
  allocationCategories: [],
  approvalMode: 'pending',
  eeCodes: ['AA01', 'BB02'],
  endDate: '2026-09-19',
  getCount: true,
  highlighting: null,
  isAdvancedFilterApplied: true,
  loadTotals: true,
  minWageUrl: null,
  onlyBorrowedEmployees: false,
  payClassCodes: ['Driver'],
  q: null,
  selectedColumns: [],
  selectedEarnings: ['REG'],
  skip: null,
  sortParams: [],
  startDate: '2026-09-06',
  take: null,
};
const employee = (code: string) => ({
  employeeCode: code,
  fullName: `Fixture ${code}`,
  eestatus: 'A',
  allocation: {
    selections: [
      { categoryName: 'Department', isDepartment: true, code: 'D', description: 'Driver' },
      {
        categoryName: 'Delivery Station Code',
        isDepartment: false,
        code: 'S',
        description: 'Station',
      },
    ],
  },
  position: 'Driver',
  payClassCode: 'Driver',
  terminalCode: 'S',
  payType: 'Hourly',
  primarySupervisor: 'Fixture Manager',
  missingPunches: 0,
  totals: { totalHours: 16, otHours: 0 },
  approvalPercentages: { employee: 100, supervisor: 100 },
});
const timecardPath = '/v4/cl/web.php/timecard/index';
/** Where the timecard page asks for its timecard, which it comes without. */
const answerPath = '/v4/cl/web.php/timecard/punch/generateTimeCard';
function timecard(
  code: string,
  period: string,
  { mismatch = false, dailyHours = 8, drift = false } = {},
) {
  const [from, to] = period.split('_') as [string, string];
  const start = Date.parse(from);
  const rows = Array.from({ length: 14 }, (_, index) => {
    const date = new Date(start + index * 86400000),
      iso = date.toISOString().slice(0, 10);
    const values: Record<string, string> = {
      date: `${['SUN', 'MON', 'TUE', 'WED', 'THU', 'FRI', 'SAT'][index % 7]} (${iso.slice(5).replace('-', '/')})`,
      paycode: 'REG',
      hours: index % 7 === 0 ? String(dailyHours) : '0',
      total_hours: index % 7 === 0 ? String(dailyHours) : '0',
    };
    // Paycom shows each punch in a span and keeps a hidden read-only copy beside it.
    const punch = (time: string) =>
      `<span class="current-timecard-cell">${time}</span><div class="readOnly-combined-cell" style="display:none">${time} edited</div>`;
    if (index % 7 === 0) {
      // A drifted response still reconciles: both punches move by half an hour.
      values.i1 = punch(drift ? '08:30 AM' : '08:00 AM');
      values.o1 = punch(dailyHours === 9 ? '05:00 PM' : drift ? '04:30 PM' : '04:00 PM');
    }
    // Paycom can leave the dated row empty and put punches and totals on a
    // following pay-code row. Extraction folds those punches into the day.
    const trailing = code === 'BB02' && index % 7 === 0;
    const render = (cells: Record<string, string>) =>
      `<tr>${headers.map((h) => `<td>${cells[h] ?? ''}</td>`).join('')}</tr>`;
    return (
      (trailing
        ? render({ date: values.date! }) + render({ ...values, date: '', hours: '4' })
        : render(values)) +
      (index % 7 === 6
        ? `<tr><td>Weekly Totals</td><td>${mismatch ? 9 : dailyHours}</td></tr>`
        : '')
    );
  }).join('');
  const identity = {
    eeCode: code,
    periodStart: `${from} 00:00:00`,
    periodEnd: `${to} 23:59:59`,
  };
  return `<script>window.TimecardInitialData = ${JSON.stringify(identity)};</script><table id="tbltimesheet"><thead><tr>${headers.map((h) => `<th data-column="${h}">${h}</th>`).join('')}</tr></thead><tbody>${rows}</tbody></table>`;
}
const timecardPage = (code: string, period: string) =>
  `<title>Timecard Editor</title><input type="password" hidden aria-label="Hidden account settings"><input name="firstrefno" type="hidden" value="${code}"><div id="timecard"></div><div id="periodtotals"></div><script>fetch('${answerPath}?eeCode=${code}&perioddates=${period}&switchedPeriods=true').then(r=>r.json()).then(answer=>{document.querySelector('#timecard').innerHTML=answer.timeCard;});</script>`;
export async function paycomFixture(
  extraRoute?: (req: http.IncomingMessage, res: http.ServerResponse) => boolean,
  env: Record<string, string> = {},
) {
  const events: string[] = [];
  const state = {
    rejection: false,
    mode: '',
    incomplete: false,
    mismatch: false,
    codes: ['AA01', 'BB02'],
    unlistedCodes: [] as string[],
    accounts: {} as Record<string, string[]>,
    accountStarts: [] as string[],
    activeByAccount: new Map<string, number>(),
    peakByAccount: new Map<string, number>(),
    timecardDelayMs: 0,
    beforeTimecard: undefined as
      ((account: string, code: string, fromPlatform: boolean) => Promise<void>) | undefined,
    slowImages: false,
    hydrate: false,
    hydrated: 0,
    // Each page's own request for its timecard takes some seconds.
    lateTable: false,
    imagesFinished: 0,
    timecardsActive: 0,
    timecardsPeak: 0,
    timecardAccountsPeak: 0,
    wrongIdentity: false,
    timecardStatus: 200,
    missingContent: new Map<string, number>(),
    readsByCode: new Map<string, number>(),
    // Reads that re-check an employee (one comparison per job, then a few random
    // spot checks). Counted apart from the reads that supply published data.
    verifications: 0,
    // Responses for later employees differ from their rendered pages yet validate.
    responseDrift: false,
    // Timecard requests from the platform's own HTTP client, not a browser: it asks
    // for no compressed encoding, which a browser always does. Each kind's overlap
    // is kept apart, overall and per account.
    httpTimecards: 0,
    httpActive: 0,
    httpPeak: 0,
    browserActive: 0,
    browserPeak: 0,
    browserByAccount: new Map<string, number>(),
    browserPeakByAccount: new Map<string, number>(),
    expiredTimecard: false,
    requests: [] as Record<string, unknown>[],
  };
  const server = http.createServer(async (req, res) => {
    if (extraRoute?.(req, res)) return;
    const url = new URL(req.url!, 'http://fixture.invalid');
    const account = decodeURIComponent(
      req.headers.cookie?.match(/(?:^|; )fixture_account=([^;]+)/)?.[1] ?? credentials.username,
    );
    const accountCodes = state.accounts[account] ?? state.codes;
    const rosterCodes = accountCodes.filter((code) => !state.unlistedCodes.includes(code));
    const logged = !state.rejection && req.headers.cookie?.includes('fixture_session=one');
    const solved = req.headers.cookie?.includes('fixture_captcha=solved');
    const chunks: Buffer[] = [];
    for await (const chunk of req) chunks.push(Buffer.from(chunk));
    const text = Buffer.concat(chunks).toString();
    res.setHeader('Content-Type', 'text/html');
    const redirect = (path: string) => {
      res.writeHead(302, { Location: path });
      res.end();
    };
    const html = (value: string) => res.end('<!doctype html>' + value);
    const answer = (value: Record<string, unknown>) => {
      res.setHeader('Content-Type', 'application/json');
      res.end(JSON.stringify(value));
    };
    const after = (delay: number) =>
      new Promise<void>((resolve) => {
        const timer = setTimeout(resolve, delay);
        res.once('close', () => {
          clearTimeout(timer);
          resolve();
        });
      });
    if (url.pathname === landing) {
      events.push('landing');
      if (logged) {
        if (state.mode === 'profile' && !req.headers.cookie?.includes('profile_done=true'))
          return redirect(profilePath);
        return html(authenticated);
      }
      return redirect(loginPath);
    }
    if (url.pathname === loginPath)
      return html(login + (state.mode === 'before-login' && !solved ? challenge : ''));
    if (url.pathname === actionPath && req.method === 'POST') {
      events.push('primary');
      const values = new URLSearchParams(text);
      if (
        state.rejection ||
        values.get('clientcode') !== credentials.clientCode ||
        (values.get('username') !== credentials.username &&
          !Object.hasOwn(state.accounts, values.get('username') ?? '')) ||
        values.get('password') !== credentials.password
      )
        return html(login + '<p>Invalid username or password</p>');
      res.setHeader(
        'Set-Cookie',
        `fixture_account=${encodeURIComponent(values.get('username')!)}; Path=/; Max-Age=3600; HttpOnly`,
      );
      return redirect(pinPath);
    }
    if (url.pathname === pinPath && req.method === 'POST') {
      events.push('pins');
      const values = new URLSearchParams(text);
      if (
        values.get('firstSecurityQuestion') !== credentials.securityAnswers[2] ||
        values.get('secondSecurityQuestion') !== credentials.securityAnswers[4]
      )
        return html(pins + '<p>Security answers are not correct</p>');
      res.setHeader('Set-Cookie', 'fixture_session=one; Path=/; Max-Age=3600; HttpOnly');
      return redirect(landing);
    }
    if (url.pathname === pinPath && url.searchParams.has('changed'))
      return html(
        pins +
          `<script>document.querySelector('#first').value='00 Three !';document.querySelector('#second').value=' Five? ';</script>`,
      );
    const manualChallenge =
      state.mode === 'changed-document'
        ? challenge.replace('this.remove()', `location.href='${pinPath}?changed=1'`)
        : state.mode === 'changed-pins'
          ? challenge.replace(
              'this.remove()',
              "document.querySelector('#first').value='changed';this.remove()",
            )
          : challenge;
    if (url.pathname === pinPath)
      return html(
        pins +
          (['after-pins', 'changed-document', 'changed-pins'].includes(state.mode)
            ? `<script>document.querySelector('form').onsubmit=e=>{if(!window.fixtureSolved){e.preventDefault();if(!document.querySelector('iframe'))document.body.insertAdjacentHTML('beforeend',${JSON.stringify(manualChallenge)});}}</script>`
            : ''),
      );
    if (url.pathname === profilePath) return html(profile);
    if (url.pathname === '/captcha/frame') return html('Fixture challenge');
    if (!logged) {
      res.writeHead(403);
      return res.end('Not authenticated');
    }
    if (url.pathname === '/v4/cl/web.php/timecardsearch/index')
      return html(
        `${authenticated}<title>Timecard Search</title><p>Employee Status Is Active</p><button>Export</button><script>fetch('/api/cl/timecard-search/employees',{method:'POST',headers:{'Content-Type':'application/json','X-CSRF-Token':'fixture-token'},body:JSON.stringify(${JSON.stringify({ ...requestBody, eeCodes: rosterCodes })})})</script>`,
      );
    if (url.pathname === '/api/cl/timecard-search/employees' && req.method === 'POST') {
      const body = JSON.parse(text);
      state.requests.push(body);
      if (req.headers['x-csrf-token'] !== 'fixture-token') {
        res.writeHead(403);
        return res.end();
      }
      res.setHeader('Content-Type', 'application/json');
      const codes = state.incomplete ? ['AA01'] : rosterCodes;
      return res.end(JSON.stringify({ eeCodes: codes, employees: codes.map(employee) }));
    }
    const period = url.searchParams.get('perioddates') ?? '';
    if (url.pathname === '/fixture/image') {
      await after(30000);
      if (res.destroyed) return;
      state.imagesFinished++;
      res.setHeader('Content-Type', 'image/png');
      return res.end();
    }
    if (url.pathname === '/fixture/hydrate') {
      await after(3000);
      if (res.destroyed) return;
      state.hydrated++;
      return html(timecard(url.searchParams.get('firstrefno')!, period, { dailyHours: 9 }));
    }
    const direct = url.pathname === answerPath;
    if (direct || url.pathname === timecardPath) {
      const code = url.searchParams.get(direct ? 'eeCode' : 'firstrefno') ?? '';
      if (!accountCodes.includes(code)) {
        res.writeHead(403);
        return res.end('Employee not in this account');
      }
      // The page's own request carries no mark of the platform's, and counts as no read.
      if (!url.searchParams.has('dispatch_timecards')) {
        if (state.lateTable) {
          await after(5000);
          if (res.destroyed) return;
          state.hydrated++;
        }
        return answer({
          success: true,
          timeCard: timecard(code, period, { mismatch: state.mismatch }),
        });
      }
      const verification = url.searchParams.get('dispatch_timecards') === '2';
      if (verification) state.verifications++;
      else if (code === accountCodes[0]) state.accountStarts.push(account);
      const active = (state.activeByAccount.get(account) ?? 0) + 1;
      state.activeByAccount.set(account, active);
      state.peakByAccount.set(account, Math.max(active, state.peakByAccount.get(account) ?? 0));
      const fromPlatform = !req.headers['accept-encoding'];
      if (fromPlatform) {
        state.httpTimecards++;
        state.httpPeak = Math.max(state.httpPeak, ++state.httpActive);
      } else {
        state.browserPeak = Math.max(state.browserPeak, ++state.browserActive);
        const tabs = (state.browserByAccount.get(account) ?? 0) + 1;
        state.browserByAccount.set(account, tabs);
        state.browserPeakByAccount.set(
          account,
          Math.max(tabs, state.browserPeakByAccount.get(account) ?? 0),
        );
      }
      if (!verification) {
        state.readsByCode.set(code, (state.readsByCode.get(code) ?? 0) + 1);
        events.push('timecard');
      }
      state.timecardsActive++;
      state.timecardsPeak = Math.max(state.timecardsPeak, state.timecardsActive);
      state.timecardAccountsPeak = Math.max(
        state.timecardAccountsPeak,
        [...state.activeByAccount.values()].filter((count) => count > 0).length,
      );
      try {
        await state.beforeTimecard?.(account, code, fromPlatform);
        await after(state.timecardDelayMs);
        if (res.destroyed) return;
        if (state.timecardStatus !== 200 && code === 'BB02') {
          res.writeHead(state.timecardStatus);
          return res.end('Provider temporarily unavailable');
        }
        if (state.expiredTimecard) {
          res.writeHead(302, { Location: '/' });
          return res.end();
        }
        if ((state.missingContent.get(code) ?? 0) > 0) {
          state.missingContent.set(code, state.missingContent.get(code)! - 1);
          if (direct) return answer({ success: false });
          return html('<title>Timecard loading failed</title><p>Try again</p>');
        }
        const shown = state.wrongIdentity && code === 'BB02' ? 'AA01' : code;
        if (direct)
          return answer({
            success: true,
            timeCard: timecard(shown, period, {
              mismatch: state.mismatch,
              drift: state.responseDrift && accountCodes.indexOf(code) >= 2,
            }),
          });
        return html(
          timecardPage(shown, period) +
            (state.slowImages ? '<img src="/fixture/image">' : '') +
            (state.hydrate
              ? `<script>fetch('/fixture/hydrate${url.search}').then(r=>r.text()).then(html=>{const doc=new DOMParser().parseFromString(html,'text/html');document.querySelector('#tbltimesheet').replaceWith(doc.querySelector('#tbltimesheet'));});</script>`
              : ''),
        );
      } finally {
        state.timecardsActive--;
        state.activeByAccount.set(account, (state.activeByAccount.get(account) ?? 1) - 1);
        if (fromPlatform) state.httpActive--;
        else {
          state.browserActive--;
          state.browserByAccount.set(account, state.browserByAccount.get(account)! - 1);
        }
      }
    }
    res.writeHead(404);
    res.end();
  });
  await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
  const url = `http://fixture.dispatch.invalid:${(server.address() as AddressInfo).port}`;
  const closeProvider = async () => {
    server.closeAllConnections();
    await new Promise<void>((resolve) => server.close(() => resolve()));
  };
  let platform: Awaited<ReturnType<typeof fixture>>;
  try {
    platform = await fixture({
      env: {
        DISPATCH_FIXTURE_PROVIDER_URL: url,
        DISPATCH_FIXTURE_TODAY: today,
        DISPATCH_BWRAP_EXECUTABLE:
          process.env.DISPATCH_BWRAP_EXECUTABLE ?? '/usr/local/libexec/dispatch-dev/bwrap',
        ...env,
      },
    });
  } catch (error) {
    await closeProvider();
    throw error;
  }
  return {
    ...platform,
    events,
    state,
    close: async () => {
      try {
        await platform.close();
      } finally {
        await closeProvider();
      }
    },
  };
}
