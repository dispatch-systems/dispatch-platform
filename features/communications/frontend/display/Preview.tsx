import { useId, useMemo, useRef } from 'react';
import { slackAttachments } from '../../api/client.js';
import { Composer } from '../conversations/Composer.js';
import { Drafts } from '../conversations/drafts.js';
import type { Changed } from '../inbox/line-reads.js';
import { ListPane } from '../page/ListPane.js';
import { phoneText } from '../../../../core/shell/frontend/lib/format.js';
import { roleText } from '../shared/format.js';
import { PartyFace } from '../conversations/party.js';
import { PaneHead } from '../shared/PaneHead.js';
import { ProfileShown } from '../conversations/Profile.js';
import { Thread } from '../conversations/Thread.js';
import { useLayout } from '../page/useLayout.js';
import { dockAt, pageLook, Shown, type Display } from './display.js';
import { sample } from './sample.js';
import { own, useLine } from '../line.js';

// Message display's preview: the Communications page as `display` has it look, drawn by the
// page's own parts with a made-up morning (`sample`), on a screen `width` by `height` (a phone's
// or a desktop's, for the page's layouts by width), Jamal's profile open or not, beside the
// conversation where the page would have it. A picture: nothing in it can be used.

const nothing = () => undefined;
/** What an update changed: nothing, as none comes. */
const UNCHANGED: Changed = { at: 0, ids: [] };
/** What its box holds: nothing, as nothing is written in it. */
const drafts = new Drafts('', '');

export function Preview({
  display,
  phone,
  profile,
  width,
  height,
  timeZone,
}: {
  display: Display;
  phone: boolean;
  /** Whether Jamal's profile is open. */
  profile: boolean;
  width: number;
  height: number;
  timeZone: string;
}) {
  const now = useMemo(() => Date.now(), []);
  // Another feature's line's conversations are all by text.
  const texts = !own(useLine());
  const {
    inbox,
    open,
    messages,
    profile: known,
    today,
    workspace,
    limits,
  } = useMemo(() => sample(now, texts), [now, texts]);
  const title = useId();
  const page = useRef<HTMLDivElement>(null);
  const layout = useLayout(page, dockAt(display));
  const docked = layout === 'docked' && display.profile_opens === 'beside';
  const about = texts
    ? phoneText(open.number ?? '')
    : [roleText(open.with), workspace.name].join(' · ');
  const section = texts ? 'messaging' : 'slack';
  return (
    <div
      className={phone ? 'display-screen phone' : 'display-screen'}
      style={{ width, height }}
      inert
    >
      {/* On a phone, the conversation open, which takes the page. */}
      <div
        className="communications reading"
        {...pageLook(display)}
        data-docked={docked || undefined}
      >
        <Shown value={display}>
          <div ref={page} className="communications-page">
            <div className="chat-frame">
              <ListPane
                inbox={inbox}
                changed={UNCHANGED}
                routes={{ groups: [], read: { error: '', retry: nothing }, choose: nothing }}
                sections={[section]}
                section={section}
                chooseSection={nothing}
                working={inbox.workspaces}
                choose={nothing}
                current={open}
                readOlder={nothing}
                olderFailed={false}
                // As the line's own page: another line's shows every day, with no Previous days.
                previousDays={texts}
                showPreviousDays={texts ? undefined : nothing}
                reach={() => Promise.resolve()}
                show={nothing}
                open={open.id}
                typing={[]}
                timeZone={timeZone}
                now={now}
                select={nothing}
                warm={nothing}
                openGroup={nothing}
                done={nothing}
                doneGroup={nothing}
              />
              <section
                className={profile ? 'pane-thread profiled' : 'pane-thread'}
                aria-label={open.with.name}
              >
                <PaneHead
                  face={<PartyFace conversation={open} size="head" />}
                  name={open.with.name}
                  about={about}
                  waits={open.state === 'waiting'}
                  waitingSince={open.waitingSince}
                  now={now}
                  open={profile}
                  opens={{}}
                  back={nothing}
                  done={nothing}
                  narrow={phone || layout === 'narrow'}
                />
                {profile && (
                  <aside className="panel profile" aria-labelledby={title}>
                    <ProfileShown
                      title={title}
                      person={open.with}
                      profile={known}
                      today={today}
                      error=""
                      workspace={workspace}
                      timeZone={timeZone}
                    />
                  </aside>
                )}
                <Thread
                  conversation={open}
                  messages={messages}
                  more={false}
                  readOlder={nothing}
                  olderFailed={false}
                  timeZone={timeZone}
                  now={now}
                  profile={{}}
                  openGroup={nothing}
                />
                <Composer
                  drafts={drafts}
                  draft="preview"
                  placeholder={`Message ${open.with.name.split(' ')[0]}`}
                  writable
                  limits={limits}
                  attachments={slackAttachments}
                  send={() => Promise.resolve()}
                />
              </section>
            </div>
          </div>
        </Shown>
      </div>
    </div>
  );
}
