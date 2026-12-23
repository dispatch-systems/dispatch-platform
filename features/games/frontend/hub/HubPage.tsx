import { useEffect, useMemo, useRef, useState } from 'react';
import type { DspView } from '../../../../core/accounts/api/index.js';
import { useCoversBar, useFillsWindow } from '../../../../core/shell/frontend/runtime/fills.js';
import { frameTheme } from '../../../../core/shell/frontend/runtime/frames.js';
import { hashQuery, replaceHashQuery } from '../../../../core/shell/frontend/runtime/navigation.js';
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
/** Where in the hub the address is, `?at=/wordy`: its first page without one. */
const addressed = () => hashQuery().get('at') ?? '/';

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
  const frame = useRef<HTMLIFrameElement>(null);
  const [opened, setOpened] = useState(() => ({ at: addressed(), time: 0 }));
  const [shown, setShown] = useState(false);
  const [playing, setPlaying] = useState(false);
  // An open game has its own way back to where the bar is, and takes the keyboard.
  useCoversBar(playing);
  useEffect(() => {
    if (playing) frame.current?.focus();
  }, [playing]);
  // Where the hub is, as it last said. Its own steps are the browser's too, so Back is its to
  // answer; an address it hasn't said is a link's, or a step from before, and opens it anew.
  const where = useRef(opened.at);
  useEffect(() => {
    const page = openPage();
    const follow = () => {
      const at = addressed();
      if (openPage() !== page || at === where.current) return;
      where.current = at;
      setPlaying(false);
      setShown(false);
      setOpened(({ time }) => ({ at, time: time + 1 }));
    };
    let up: Window | undefined;
    const say = (to: Window, told: HubTold) =>
      to.postMessage({ dispatchGames: 1, ...told }, origin);
    const listen = (event: MessageEvent) => {
      const hub = frame.current?.contentWindow;
      const said = heardFromHub(event, hub, origin);
      if (!hub || !said) return;
      if (said.kind === 'ready') {
        up = hub;
        setShown(true);
        say(hub, { who, theme: frameTheme() });
      } else if (said.kind === 'ticket') {
        ticket().then(
          (answer) => say(hub, answer),
          () => say(hub, { ticket: null }),
        );
      } else if (openPage() === page) {
        where.current = said.at;
        replaceHashQuery(said.at === '/' ? {} : { at: said.at });
        setPlaying(said.playing);
      }
    };
    const theme = new MutationObserver(() => {
      const hub = frame.current?.contentWindow;
      if (hub && hub === up) say(hub, { theme: frameTheme() });
    });
    window.addEventListener('hashchange', follow);
    window.addEventListener('message', listen);
    theme.observe(document.documentElement, { attributeFilter: ['data-theme'] });
    return () => {
      window.removeEventListener('hashchange', follow);
      window.removeEventListener('message', listen);
      theme.disconnect();
    };
  }, [origin, who, ticket]);
  return (
    <iframe
      key={opened.time}
      ref={frame}
      className="games-hub"
      title="Games"
      src={origin + (hubAddress(origin, opened.at) ?? '/')}
      allow="clipboard-write; web-share"
      // Unseen until its page is up, as an empty frame is white whatever the theme.
      data-shown={shown}
      onLoad={() => setShown(true)}
    />
  );
}
