import http from 'node:http';
import type { Dispatch } from '../../../../core/shell/tests/support/fixtures.js';
import { demo } from '../../../../core/shell/tests/support/support.js';

/** What gives a server under test a hub at `origin`. */
export const hubEnv = (origin: string) => ({
  DISPATCH_DEV_GAMES_HUB_ORIGIN: origin,
  DISPATCH_DEV_GAMES_HUB_SECRET: 'a-secret-of-the-hubs',
});

/** Gives the demo member at `dsp` a role that plays, which theirs doesn't, and answers their id. */
export async function letsPlay(owner: Awaited<ReturnType<Dispatch['client']>>, dsp: string) {
  await owner.select(dsp);
  const role = await owner.post('/api/dsp/roles', { name: 'Player', permissions: ['games.play'] });
  const members = (await owner.get('/api/dsp/members')).value;
  const row = members.find((m: { email: string }) => m.email === demo.member);
  await owner.post(`/api/dsp/members/${row.id}`, { role: role.value.id });
  return row.userId as string;
}

/**
 * A page that says what the hub's does and shows what it is told: who is here, the theme, the
 * tickets given, and how often it was opened from its server. Its steps are the dashboard's to
 * keep, and a game is open at `/wordy`, with a way back to the first page.
 */
const PAGE = `<!doctype html><html><head><style>
  body { margin: 0; padding: 24px; font: 600 18px system-ui; background: #fff; color: #111827; }
  [data-theme='dark'] body { background: #14161a; color: #f3f4f6; }
  nav { display: flex; gap: 20px; margin-bottom: 24px; } button { font: inherit; }
</style></head><body>
<nav><button data-to="/">Home</button><button data-to="/wordy">Wordy</button>
<button data-to="/boards">Leaderboards</button><button id="ask">Sign in</button>
<button data-to="/" data-back>Back</button></nav>
<h1></h1><p id="who"></p><p id="tickets"></p>
<script>
  const say = (message) => parent.postMessage({ dispatchGames: 1, ...message }, '*');
  const show = () => {
    document.querySelector('h1').textContent = location.pathname;
    say({ at: location.pathname, playing: location.pathname === '/wordy' });
  };
  const turn = (to) => { history.replaceState(null, '', to); show(); };
  for (const button of document.querySelectorAll('[data-to]'))
    button.onclick = () => {
      const { to, back } = button.dataset;
      say({ to, back: back !== undefined });
      turn(to);
    };
  document.querySelector('#ask').onclick = () => say({ ticket: true });
  addEventListener('message', ({ data, source }) => {
    if (source !== parent || data.dispatchGames !== 1) return;
    if (data.go) turn(data.go);
    if (data.theme) document.documentElement.dataset.theme = data.theme;
    if ('who' in data) document.querySelector('#who').textContent = JSON.stringify(data.who);
    if ('ticket' in data) {
      const ticket = data.ticket && JSON.parse(atob(data.ticket.split('.')[0].replaceAll('-', '+').replaceAll('_', '/')));
      document.querySelector('#tickets').textContent += ticket ? ticket.kind + ';' : 'none;';
    }
  });
  say({ ready: true });
  show();
</script></body></html>`;

/** Serves the page at every address of a port of its own. */
export async function standIn() {
  const opened: string[] = [];
  const server = http.createServer((req, res) => {
    if (req.headers['sec-fetch-dest'] === 'iframe') opened.push(req.url!);
    res.writeHead(200, { 'content-type': 'text/html' });
    res.end(PAGE);
  });
  await new Promise<void>((resolve) => server.listen(0, resolve));
  return {
    origin: `http://localhost:${(server.address() as { port: number }).port}`,
    /** The addresses frames were opened at, in order. */
    opened,
    close: () =>
      new Promise<void>((resolve) => {
        server.close(() => resolve());
        server.closeAllConnections();
      }),
  };
}
