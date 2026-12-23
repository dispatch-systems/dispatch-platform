import type { FrameTheme } from '../../../../core/shell/frontend/runtime/frames.js';

// What the hub's page and the Games page showing it say to each other: each message is
// `{ dispatchGames: 1, … }`, taken only from the other's window at the other's address.

/** The member the hub is opened for, by Dispatch's ids: none for its administrator. */
export type Who = { dsp: string; member: string };

/**
 * What the hub says: that its page is up, that it needs a ticket, that it takes a step `to` another
 * of its pages, or `back` to one, or which is up.
 */
export type HubSaid =
  | { kind: 'ready' }
  | { kind: 'ticket' }
  | { kind: 'step'; to: string; back: boolean }
  | { kind: 'at'; at: string; playing: boolean };

/** What the Games page answers, and the page of the hub's that Back, Forward or a link leads to. */
export type HubTold =
  | { who: Who | null; theme: FrameTheme }
  | { ticket: string | null }
  | { theme: FrameTheme }
  | { go: string };

/** `at` as an address of the hub's own at `origin`, or none when it isn't one. */
export function hubAddress(origin: string, at: unknown) {
  if (typeof at !== 'string' || !at.startsWith('/') || at.length > 500 || !URL.canParse(at, origin))
    return undefined;
  const url = new URL(at, origin);
  return url.origin === origin ? url.pathname + url.search + url.hash : undefined;
}

/** What `event` says, when it is the hub at `origin` in `source` saying something it may. */
export function heardFromHub(
  event: Pick<MessageEvent, 'source' | 'origin' | 'data'>,
  source: Window | null | undefined,
  origin: string,
): HubSaid | undefined {
  if (!source || event.source !== source || event.origin !== origin) return undefined;
  const said = event.data as Record<string, unknown> | null;
  if (typeof said !== 'object' || said?.dispatchGames !== 1) return undefined;
  if (said.ready === true) return { kind: 'ready' };
  if (said.ticket === true) return { kind: 'ticket' };
  const to = hubAddress(origin, said.to);
  if (to !== undefined) return { kind: 'step', to, back: said.back === true };
  const at = hubAddress(origin, said.at);
  return at === undefined ? undefined : { kind: 'at', at, playing: said.playing === true };
}
