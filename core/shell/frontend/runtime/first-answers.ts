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

/** The page's own answer to a read made in `view`: none when it has none, or not to that. */
export function firstAnswer(url: string, view = ''): unknown {
  if (performance.now() > OPENING_MS) forgetFirstAnswers();
  if (url.startsWith(VIEWED) && view !== token) return undefined;
  const answer = answers[url];
  delete answers[url];
  return answer;
}
/** The view of the DSP `id` the page came with, to show while the server opens it. */
export const firstView = (id: string) => (id === dsp?.id ? firstAnswer(VIEW) : undefined);
/** Lets go of those left, as something they answer may change, or whoever they're for left. */
export function forgetFirstAnswers() {
  answers = {};
}
