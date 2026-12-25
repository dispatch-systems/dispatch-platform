import http from 'node:http';
import type { AddressInfo } from 'node:net';

// Paycom's API for one made-up client, as a connection with an SID and a Token meets it: it
// answers only requests signed with them, refuses a function the client has switched off, and
// pages its lists, saying how many rows there are in all.

/** One punch: what the clock showed (YYYY-MM-DDTHH:MM), and Paycom's two-letter kind. */
export type ApiPunch = { at: string; type: string };
export type ApiEmployee = {
  code: string;
  /** On leave, which its directory lists apart from the active. */
  onLeave?: boolean;
  name: string;
  department: string;
  station: string;
  position: string;
  /** Their cell phone's number, and their own email address. */
  phone?: string;
  email?: string;
  punches: ApiPunch[];
};

export interface PaycomApi {
  /** Where it answers, as `DISPATCH_FIXTURE_PROVIDER_URL` names it. */
  url: string;
  /** The functions the client has switched off, by the last word of their address:
   * `employeedirectory`, `employee`, `punchhistory`, `punchaudit` or `category`. */
  off: Set<string>;
  /** Whether the client has it round punches, to the hour, as only its punch audit says. */
  rounds: boolean;
  /** How many of the next requests it refuses as too many, asking for each again at once. */
  throttled: number;
  /** The path and query of every request it answered with rows. */
  answered: string[];
  /** When it was asked for someone's punches, each time, in epoch ms. */
  punchesAsked: number[];
  close(): Promise<void>;
}

const ROOT = '/v4/rest/index.php/api/';
/** The most rows it puts on a page, however many are asked for, so that a short roster pages. */
const PAGE = 2;

export async function paycomApi(client: {
  sid: string;
  token: string;
  employees: ApiEmployee[];
}): Promise<PaycomApi> {
  const off = new Set<string>();
  const answered: string[] = [];
  const punchesAsked: number[] = [];
  const api = { off, answered, punchesAsked, throttled: 0, rounds: false };
  const signed = `Basic ${Buffer.from(`${client.sid}:${client.token}`).toString('base64')}`;
  const server = http.createServer((request, response) => {
    const url = new URL(request.url ?? '/', 'http://fixture.dispatch.invalid');
    const answer = (status: number, body: unknown, headers: Record<string, string> = {}) => {
      response.writeHead(status, { 'content-type': 'application/json', ...headers });
      response.end(JSON.stringify(body));
    };
    if (!url.pathname.startsWith(ROOT)) return answer(404, { result: false });
    if (request.headers.authorization !== signed) return answer(401, { result: false });
    if (api.throttled > 0) {
      api.throttled -= 1;
      return answer(429, { result: false }, { 'retry-after': '0' });
    }
    const path = url.pathname.slice(ROOT.length).replace(/\/$/, '');
    const name = path.split('/').at(-1)!;
    const punches = ['punchhistory', 'punchaudit'].includes(name);
    const fn = path.startsWith('v1/employee/') && !punches ? 'employee' : name;
    if (off.has(fn)) return answer(403, { result: false });
    /** A list, a page of it at a time. */
    const list = (rows: unknown[]) => {
      const page = Number(url.searchParams.get('page') ?? 1);
      const size = Math.min(Number(url.searchParams.get('pagesize') ?? 25), PAGE);
      const from = (page - 1) * size;
      answered.push(`${path}${url.search}`);
      // With nothing to list, it answers as if it had failed.
      if (from >= rows.length) {
        const errors = ['No Content Found'];
        return answer(200, { result: false, data: '', errors, errorCount: 1, records: 0 });
      }
      answer(
        from + size < rows.length ? 206 : 200,
        { result: true, data: rows.slice(from, from + size) },
        { 'x-total-count': String(rows.length) },
      );
    };
    if (path === 'v1/employeedirectory') {
      const status = url.searchParams.get('eestatus');
      return list(
        client.employees
          .map((employee) => ({
            eecode: employee.code,
            eename: employee.name,
            eestatus: employee.onLeave ? 'V' : 'A',
            deptdesc: employee.department,
            cat1: 'DRV',
            cat2: employee.station,
          }))
          .filter((row) => !status || row.eestatus === status),
      );
    }
    if (path === 'v1/cl/category') {
      return list([
        { catcode: 1, catdesc: 'Job' },
        { catcode: 2, catdesc: 'Delivery Station Code' },
      ]);
    }
    const [, code, rest] =
      /^v1\/employee\/([A-Za-z0-9]+)(?:\/(punchhistory|punchaudit))?$/.exec(path) ?? [];
    const employee = client.employees.find((each) => each.code === code);
    if (!employee) return answer(404, { result: false });
    if (!rest) {
      answered.push(path);
      const { position, phone = '', email = '' } = employee;
      return answer(200, {
        result: true,
        data: { position, primary_phone: phone, primary_phone_type: '2', personal_email: email },
      });
    }
    punchesAsked.push(Date.now());
    const from = Number(url.searchParams.get('startdate'));
    const to = Number(url.searchParams.get('enddate'));
    // Whatever the client's own time zone, it writes its office's offset after the clock.
    const written = (punch: ApiPunch) => `${punch.at}:00-06:00`;
    const punched = employee.punches.filter((punch) => {
      const at = Date.parse(written(punch)) / 1000;
      return at >= from && at <= to;
    });
    if (rest === 'punchaudit' && punched.length > 0) {
      answered.push(path);
      const active = punched.map((punch) => {
        const [date, clock] = punch.at.split('T') as [string, string];
        const [year, month, day] = date.split('-');
        const shown = (hour: number, minute: string) =>
          `${String(hour % 12 || 12).padStart(2, '0')}:${minute} ${hour < 12 ? 'AM' : 'PM'}`;
        const [hour, minute] = clock.split(':') as [string, string];
        return {
          punchtype: punch.type,
          punchdate: `${month}/${day}/${year}`,
          punchtime: shown(Number(hour), minute),
          effective: shown(Number(hour), api.rounds ? '00' : minute),
        };
      });
      return answer(200, { result: true, data: { eecode: employee.code, active } });
    }
    list(
      punched.map((punch) => ({
        entrytype: 1,
        punchtime: written(punch),
        punchtype: punch.type,
        eecode: employee.code,
        isdeleted: 0,
      })),
    );
  });
  await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
  return Object.assign(api, {
    url: `http://fixture.dispatch.invalid:${(server.address() as AddressInfo).port}`,
    close: () => new Promise<void>((resolve) => server.close(() => resolve())),
  });
}
