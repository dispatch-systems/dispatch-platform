/**
 * What a dashboard page and a frame it shows say to each other. A frame is a page of a
 * feature's own at the dashboard's address, under rules of its own
 * (`core/server/backend/http/frame.rs`): it holds no session of the member's, so whatever it
 * needs of the server it asks of the page that shows it.
 */
export type FrameEnvelope = { dispatchFrame: 1; theme?: FrameTheme; message?: unknown };
export type FrameTheme = 'light' | 'dark';

const envelope = (data: unknown): FrameEnvelope | undefined =>
  typeof data === 'object' && data !== null && (data as FrameEnvelope).dispatchFrame === 1
    ? (data as FrameEnvelope)
    : undefined;

/** What `event` carries from `source`, when it is this address's own. */
export function frameEnvelope(event: MessageEvent, source: Window | null | undefined) {
  return source && event.source === source && event.origin === location.origin
    ? envelope(event.data)
    : undefined;
}

/** The theme the dashboard is in now. */
export const frameTheme = (): FrameTheme =>
  document.documentElement.dataset.theme === 'dark' ? 'dark' : 'light';

/**
 * A frame's side: hears what the page that shows it says, keeps the dashboard's theme as it
 * changes, and returns how to say something back.
 */
export function frameHost(heard: (message: unknown) => void) {
  const host = window.parent;
  window.addEventListener('message', (event) => {
    const said = frameEnvelope(event, host);
    if (!said) return;
    if (said.theme) document.documentElement.dataset.theme = said.theme;
    if ('message' in said) heard(said.message);
  });
  return (message: unknown) =>
    host.postMessage({ dispatchFrame: 1, message } satisfies FrameEnvelope, location.origin);
}
