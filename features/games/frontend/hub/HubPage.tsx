import { useEffect, useMemo, useRef, useState } from 'react';
import type { DspView } from '../../../../core/accounts/api/index.js';
import { useCoversBar, useFillsWindow } from '../../../../core/shell/frontend/runtime/fills.js';
import { frameTheme } from '../../../../core/shell/frontend/runtime/frames.js';
import {
  hashQuery,
  pushHashQuery,
  replaceHashQuery,
} from '../../../../core/shell/frontend/runtime/navigation.js';
import { hubTicket, platformHubTicket } from '../../api/client.js';
import type { HubTicket } from '../../api/generated/HubTicket.js';
import { heardFromHub, hubAddress, type HubTold, type Who } from './messages.js';
import './hub.css';

/** The games hub as a member's Games page. */
export function HubPage({ origin, view }: { origin: string; view: DspView }) {
  // The platform owner is there as its administrator, but where they act as a DSP's member.
  const who = useMemo(
    () => (view.acting.platformOwner ? null : { dsp: view.dsp.id, member: view.acting.id }),
    [view],
  );
  return <Hub origin={origin} who={who} ticket={hubTicket} />;
}

/** The games hub as the platform owner's Games page: its administration. */
export const HubAdminPage = ({ origin }: { origin: string }) => (
  <Hub origin={origin} who={null} ticket={platformHubTicket} />
);

/** The dashboard's page the address names, without what the page keeps there. */
const openPage = () => location.hash.split('?')[0];
/** The page of the hub's that this step of the browser's history was taken from. */
const cameFrom = () => (history.state as { from?: string } | null)?.from;

/**
 * The hub, filling the page. It isn't core's `Frame`, which shows a page of the dashboard's own
 * address and names the member's view to it: the hub is another site, told only who is here, and
 * given a ticket when it asks for one.
 */
function Hub({
  origin,
  who,
  ticket,
}: {
  origin: string;
  who: Who | null;
  ticket: () => Promise<HubTicket>;
}) {
  useFillsWindow();
  // The hub's page where the address names none, `?at=/wordy`: its administrator's is their own.
  const home = who ? '/' : '/admin';
  const frame = useRef<HTMLIFrameElement>(null);
  const [opened, setOpened] = useState(() => ({ at: hashQuery().get('at') ?? home, time: 0 }));
  const [shown, setShown] = useState(false);
  const [playing, setPlaying] = useState(false);
  // An open game has its own way back to where the bar is, and takes the keyboard.
  useCoversBar(playing);
  useEffect(() => {
    if (playing) frame.current?.focus();
  }, [playing]);
  // Which of its pages the hub shows, or was last sent to. Its steps are kept here, as the
  // browser's own, since those of a frame lead nowhere once the frame is another.
  const where = useRef(opened.at);
  /** The hub's window, once its page is up in it. */
  const up = useRef<Window>(undefined);
  useEffect(() => {
    const page = openPage();
    const say = (to: Window, told: HubTold) =>
      to.postMessage({ dispatchGames: 1, ...told }, origin);
    const address = (at: string): Record<string, string> => (at === home ? {} : { at });
    const follow = () => {
      const at = hashQuery().get('at') ?? home;
      if (openPage() !== page || at === where.current) return;
      where.current = at;
      const hub = frame.current?.contentWindow;
      if (hub && hub === up.current) return say(hub, { go: at });
      setPlaying(false);
      setShown(false);
      setOpened(({ time }) => ({ at, time: time + 1 }));
    };
    const listen = (event: MessageEvent) => {
      const hub = frame.current?.contentWindow;
      const said = heardFromHub(event, hub, origin);
      if (!hub || !said) return;
      if (said.kind === 'ready') {
        up.current = hub;
        setShown(true);
        return say(hub, { who, theme: frameTheme() });
      }
      if (said.kind === 'ticket')
        return void ticket().then(
          (answer) => say(hub, answer),
          () => say(hub, { ticket: null }),
        );
      // Said as the dashboard went to a page of its own, the address isn't the hub's.
      if (openPage() !== page) return;
      const from = where.current;
      where.current = said.kind === 'step' ? said.to : said.at;
      if (said.kind === 'at') {
        setPlaying(said.playing);
        if (said.at !== from) replaceHashQuery(address(said.at));
      } else if (!said.back) pushHashQuery(address(said.to), { from });
      else if (cameFrom() === said.to) history.back();
      else replaceHashQuery(address(said.to));
    };
    const theme = new MutationObserver(() => {
      const hub = frame.current?.contentWindow;
      if (hub && hub === up.current) say(hub, { theme: frameTheme() });
    });
    window.addEventListener('hashchange', follow);
    window.addEventListener('message', listen);
    theme.observe(document.documentElement, { attributeFilter: ['data-theme'] });
    return () => {
      window.removeEventListener('hashchange', follow);
      window.removeEventListener('message', listen);
      theme.disconnect();
    };
  }, [origin, home, who, ticket]);
  return (
    <iframe
      key={opened.time}
      ref={frame}
      className="games-hub"
      title="Games"
      src={origin + (hubAddress(origin, opened.at) ?? home)}
      allow="clipboard-write; web-share"
      // Unseen until its page is up, as an empty frame is white whatever the theme.
      data-shown={shown}
      onLoad={() => setShown(true)}
    />
  );
}
