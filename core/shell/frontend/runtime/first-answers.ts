/**
 * What the dashboard asks for first, as the server answered it in the page itself
 * (`core/server/backend/http/first.rs`), so it opens without a trip for each. Each is the first
 * asker's alone, and only as the page opens: later, or once anything is written, it's asked for.
 */
type Answers = Record<string, unknown>;
const VIEW = '/api/session/dsp';
/** The answers a view reads, given only to the view they were read in. */
const VIEWED = '/api/dsp/';
/** How long after someone goes to the page its answers stand in for the server's. */
const OPENING_MS = 10_000;

/** The page's scripts run once it's all read, so they're there as this loads. Read, they're taken
 * out of it, as whoever signs in here next may have the same page. */
const element = typeof document === 'undefined' ? null : document.getElementById('first-answers');
element?.remove();
let answers = (element ? JSON.parse(element.textContent) : {}) as Answers;
const { token, dsp } = (answers[VIEW] ?? {}) as { token?: string; dsp?: { id: string } };
const dspId = dsp?.id;

/** The page's own answer to a request, posting `body` when there's one, made in `view`: none when
 * it has none, or not to that. */
export function firstAnswer(url: string, body?: unknown, view = ''): unknown {
  if (performance.now() > OPENING_MS) forgetFirstAnswers();
  const answer = answers[url];
  if (answer === undefined) return undefined;
  const asked =
    url === VIEW
      ? JSON.stringify(body) === JSON.stringify({ dspId })
      : body === undefined && (!url.startsWith(VIEWED) || view === token);
  if (!asked) return undefined;
  delete answers[url];
  return answer;
}
/** Lets go of those left, as something they answer may change, or whoever they're for left. */
export function forgetFirstAnswers() {
  answers = {};
}
