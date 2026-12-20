import { useCallback, useEffect, useMemo, useRef } from 'react';
import { SlidersHorizontal, SquarePen } from 'lucide-react';
import type { DspView } from '../../../../core/accounts/api/index.js';
import type { Communications, Conversation, Group } from '../../api/index.js';
import { markGroupDone } from '../../api/client.js';
import { finishSlack } from '../../../slack/api/client.js';
import { useSlackReturn } from '../../../slack/frontend/index.js';
import { ErrorBox, Header, Loading } from '../../../../core/shell/frontend/ui/index.js';
import { navigate, settingsHash } from '../../../../core/shell/frontend/runtime/navigation.js';
import { can } from '../../../../core/shell/frontend/runtime/permissions.js';
import { hasFeature } from '../../../../core/shell/frontend/runtime/features.js';
import { cacheLimits } from '../../../../core/shell/frontend/runtime/data-cache.js';
import { useCoversBar } from '../../../../core/shell/frontend/runtime/fills.js';
import { prefetchRouteData } from '../../../../core/shell/frontend/runtime/route-prefetch.js';
import { settingsPage } from '../../../../core/shell/frontend/runtime/slots.js';
import { useAction } from '../../../../core/shell/frontend/runtime/useAction.js';
import { dockAt, pageLook, Shown, useDisplay } from '../display/display.js';
import { nextWaiting, rows, waitingIn } from '../inbox/inbox.js';
import {
  lists,
  mixes,
  openingSection,
  sectionNamed,
  SECTIONS,
  type Section,
} from '../inbox/sections.js';
import { routeGroups, routeRows, rowTarget } from '../todays-routes/todays-routes.js';
import { draftsOf } from '../conversations/drafts.js';
import { memberTarget } from '../slack/members.js';
import { ConversationPane } from '../conversations/ConversationPane.js';
import { useConversationReads } from '../conversations/useConversation.js';
import { CopyChatLink } from '../slack/CopyChatLink.js';
import { GroupDraft } from '../slack/groups/GroupDraft.js';
import { GroupPane } from '../slack/groups/GroupPane.js';
import { ListPane } from './ListPane.js';
import { NewMessage } from './NewMessage.js';
import { PhonesOffline } from '../texting/PhonesOffline.js';
import { VIEWS, type RoutesShown } from './section-views.js';
import { Sections } from './Sections.js';
import { ConnectSlack, UpdateSlack } from '../slack/Setup.js';
import { beforeToday } from '../inbox/headings.js';
import { useInbox } from '../inbox/useInbox.js';
import { dayOf } from '../shared/format.js';
import { useLayout } from './useLayout.js';
import { useOpenedPane } from './useOpenedPane.js';
import { useNow } from './useNow.js';
import { useRemembered } from './useRemembered.js';
import { useShortcuts } from './useShortcuts.js';
import { useTodaysRoutes } from '../todays-routes/useTodaysRoutes.js';
import { DISPATCH_PHONE, keptAt, Line, own, useLine, type TextingLine } from '../line.js';
import { ViewToggle, type RoutesView } from '../todays-routes/ViewToggle.js';

// Composes inbox and conversation reads, page-lived text drafts, and the selected pane, of a line:
// Dispatch Phone's own, or another feature's, on its own page.

/** How many of the first waiting are read before they're opened. */
const WARMED = 3;

export function CommunicationsPage({
  view,
  user,
  line = DISPATCH_PHONE,
}: {
  view: DspView;
  user: string;
  line?: TextingLine;
}) {
  return (
    <Line.Provider value={line}>
      <LinePage view={view} user={user} />
    </Line.Provider>
  );
}

function LinePage({ view, user }: { view: DspView; user: string }) {
  const line = useLine();
  const timeZone = view.dsp.timezone;
  const page = useRef<HTMLDivElement>(null);
  const display = useDisplay(line.display);
  const layout = useLayout(page, dockAt(display));
  // The profile open as each conversation opens, as the member may keep it: not with one pane at a
  // time, where it would cover the conversation.
  const kept = display.keep_profile_open && layout !== 'phone';
  // Beside the conversation with room for it, unless the member has it over the conversation.
  const docked = layout === 'docked' && display.profile_opens === 'beside';
  const displaySettings = settingsHash(view.dsp.id, 'display', view);
  const warmSettings = () => {
    const host = settingsPage();
    if (host) prefetchRouteData(host, view);
  };
  const manages = can(view, 'connections.manage');
  const remembered = keptAt(line, view.dsp.id);
  const [chosen, choose] = useRemembered('workspace', remembered, user);
  const [chosenSection, chooseSection] = useRemembered('section', remembered, user);
  const [chosenView, chooseView] = useRemembered('routes-view', remembered, user);
  // The day Recents' Previous days were shown on, as they stay shown until it ends.
  const [previousOn, showPreviousOn] = useRemembered('previous-days', remembered, user);
  // The sections the DSP has, and of them the one shown: the one chosen, else the one the page
  // opened on, the first with conversations as the DSP's list first reads, where it stays while
  // it's open, though another gains some; with none, Slack's, empty until it's connected.
  const openedOn = useRef<{ dsp: string; section?: Section }>(undefined);
  const shownOf = (read: Communications | undefined) => {
    const sections: Section[] = SECTIONS.filter((each) => read && each.offered(read)).map(
      (each) => each.id,
    );
    if (read && openedOn.current?.dsp !== view.dsp.id)
      openedOn.current = { dsp: view.dsp.id, section: openingSection(sections, read) };
    const section =
      sections.find((each) => each === chosenSection) ??
      sections.find((each) => each === openedOn.current?.section) ??
      sections[0] ??
      'slack';
    return { sections, section };
  };
  // Of the workspace chosen while a section of workspaces shows, as Slack is; else of every one.
  const { inbox, team, changed, error, refresh, show, showGroup, readOlder, olderFailed } =
    useInbox(chosen, (read) => sectionNamed(shownOf(read).section).workspaces);
  // The conversations read, kept so each opens at once once read, and read before they're opened.
  const reads = useConversationReads(view.dsp.id, changed, timeZone);
  const warm = useCallback((id: string) => reads.warm(id), [reads]);
  const texting = Boolean(inbox?.texting);
  const hasPhone = Boolean(inbox?.phones.length);
  const { sections, section } = shownOf(inbox);
  const model = sectionNamed(section);
  const shows = VIEWS[section];
  // Read while Today's Routes or Recents, which lists its conversations, shows.
  const todays = useTodaysRoutes(
    sections.includes('routes') && lists(section, 'routes'),
    changed,
    inbox,
  );
  // Grouped again only as Today's Routes or the list answers anew, not as the page draws again.
  const todaysRoutes = todays.read?.value;
  const routeList = useMemo(
    () => (todaysRoutes && inbox ? routeGroups(routeRows(todaysRoutes, inbox.conversations)) : []),
    [todaysRoutes, inbox],
  );
  // Slack sends those who connected or updated it from here back here, to finish.
  const returned = useSlackReturn(async (state, code) => {
    try {
      await finishSlack(state, code);
    } finally {
      refresh();
    }
  });
  const {
    pane,
    open,
    group,
    drafting,
    reading,
    pinnedNow,
    composing,
    setComposing,
    picks,
    setPicks,
    draft,
    setDraft,
    listedGroup,
    current,
    select,
    openGroup,
    closed,
    seen,
    seenGroup,
    reach,
    go,
    chooseWorkspace,
    showSection,
    startGroup,
    sentGroup,
  } = useOpenedPane({
    phone: layout === 'phone',
    inbox,
    section,
    sections,
    choose,
    chooseSection,
    showGroup,
  });
  const drafts = useMemo(() => draftsOf(view.dsp.id, user), [view.dsp.id, user]);
  const now = useNow();
  const today = dayOf(now, timeZone);
  // Whether Recents shows the days before today: another line's shows every day, with no Previous
  // days.
  const previousDays = !own(line) || previousOn === today;
  // Choosing the board leaves what's open for it.
  const chooseRoutesView = (next: RoutesView) => {
    chooseView(next);
    if (next === 'board') closed();
  };
  const working = inbox?.workspaces.filter((workspace) => workspace.on) ?? [];
  const listedTeam = model.workspaces ? team : undefined;
  const shownRows = inbox ? rows(inbox, section, listedTeam, shows.read?.(routeList)) : [];
  // Today's Routes as a board across the page, as the member chose, but one pane at a time, and
  // while nothing is open: what opens, from a row, a link or a chip, shows in the list, and the
  // board comes back once nothing is.
  const routesView: RoutesView = chosenView === 'board' ? 'board' : 'list';
  const boardable = layout !== undefined && layout !== 'phone';
  const board = shows.board !== undefined && routesView === 'board' && boardable && !reading;
  // Side by side, something is always open: the first listed with a conversation, until another
  // is chosen, and as the page widens to show both, but none Previous days hides; on the board,
  // nothing.
  const firstShown =
    mixes(section) && !previousDays
      ? shownRows.find((each) => !beforeToday(each.row, { timeZone, now }))
      : shownRows[0];
  const first = shows.first ? shows.first(routeList) : firstShown?.row;
  const firstGroup = !shows.first && firstShown?.kind === 'group';
  useEffect(() => {
    if (open || group || drafting || board || !first || !layout || layout === 'phone') return;
    if (firstGroup) openGroup(first.id);
    else select(first.id);
  }, [open, group, drafting, board, first, firstGroup, layout, select, openGroup]);
  // The first few waiting of those shown, the likeliest opened next, read once the page has read
  // what it opened, and again once an update changes them.
  const waitingFirst = shownRows
    .filter((each) => each.kind === 'conversation' && each.row.state === 'waiting')
    .slice(0, WARMED)
    .map((each) => each.row.id)
    .join(' ');
  useEffect(() => {
    if (!waitingFirst) return;
    const later = setTimeout(() => {
      for (const id of waitingFirst.split(' ')) reads.warm(id);
    }, cacheLimits.preloadDelayMs);
    return () => clearTimeout(later);
  }, [reads, waitingFirst, changed]);
  // Once what's open is answered, Next waiting opens the one waiting longest of those shown.
  const waitingNext = nextWaiting(shownRows, open ?? group);
  const next =
    waitingNext &&
    (() =>
      waitingNext.kind === 'group' ? openGroup(waitingNext.row.id) : select(waitingNext.row.id));
  useShortcuts(page, layout !== undefined && layout !== 'phone');
  // While Slack shows: each update brings the workspaces as they are, so it goes once Slack is
  // updated.
  const updating =
    manages && model.workspaces ? (inbox?.workspaces.filter((each) => each.needsUpdate) ?? []) : [];
  // Done on a row shows it done at once, as Done in what's open does, and as the server had it
  // once that's saved. One that fails has the list read afresh, as the server has it.
  const marking = useAction(async (conversation: Conversation) =>
    show(await line.texting.markDone(conversation.id, conversation.last)),
  );
  const done = (conversation: Conversation) => {
    show({ ...conversation, state: 'done', waitingSince: null });
    void marking.run(conversation).then((saved) => {
      if (!saved) refresh();
    });
  };
  const markingGroup = useAction(async (listed: Group) =>
    showGroup(await markGroupDone(listed.id, listed.last)),
  );
  const doneGroup = (listed: Group) => {
    showGroup({ ...listed, state: 'done', waitingSince: null });
    void markingGroup.run(listed).then((saved) => {
      if (!saved) refresh();
    });
  };
  // Slack is Dispatch Phone's own line's to connect.
  const connect =
    own(line) && manages && inbox?.workspaces.length === 0 && inbox.phones.length === 0;
  // On a phone, what's open has the window from its top, the app's bar's place too, once it's
  // drawn with its Back, which leads to the list, under the bar.
  useCoversBar(layout === 'phone' && Boolean(reading) && inbox !== undefined && !connect);
  const unlisted =
    pinnedNow && !shownRows.some((each) => each.row.id === pinnedNow.row.id)
      ? pinnedNow
      : undefined;
  // Today's Routes as the page reads it, which its list and its board show.
  const routes: RoutesShown = {
    groups: routeList,
    read: { routes: todaysRoutes, error: todays.error, retry: todays.refresh },
    choose: (row) => go(rowTarget(row)),
    driver: current?.driverId,
    view: boardable ? { shown: 'list', choose: chooseRoutesView } : undefined,
  };
  // The DSP's phones offline: in the heading, or on a phone, a line of their own under it.
  const offline = <PhonesOffline phones={inbox?.phones ?? []} now={now} />;
  // New message: in the heading, or on a phone, over the list's corner, in a thumb's reach.
  const compose = (working.length > 0 || hasPhone) && (
    <button className="primary compose" aria-label="New message" onClick={() => setComposing(true)}>
      <SquarePen size={16} />
      <span>New message</span>
    </button>
  );
  return (
    <div
      ref={page}
      className={reading ? 'communications reading' : 'communications'}
      {...pageLook(display)}
      data-docked={docked || undefined}
    >
      <Shown value={display}>
        <div className="communications-page" inert={updating.length > 0}>
          <Header title={line.name}>
            {layout !== 'phone' && offline}
            {sections.length > 0 && displaySettings && (
              <button
                aria-label="Display"
                onPointerEnter={warmSettings}
                onFocus={warmSettings}
                onClick={() => navigate(displaySettings)}
              >
                <SlidersHorizontal size={16} />
                <span>Display</span>
              </button>
            )}
            {working.length > 0 && <CopyChatLink workspaces={working} />}
            {layout !== 'phone' && compose}
          </Header>
          {layout === 'phone' && offline}
          <ErrorBox message={error} />
          {!inbox ? (
            !error && <Loading />
          ) : connect ? (
            <ConnectSlack busy={returned.busy} />
          ) : board ? (
            shows.board?.({
              tools: (
                <>
                  {sections.length > 1 && (
                    <Sections
                      sections={sections}
                      section={section}
                      waiting={waitingIn(inbox)}
                      choose={showSection}
                    />
                  )}
                  <ViewToggle view="board" choose={chooseRoutesView} />
                </>
              ),
              routes,
              typing: inbox.typing.writing,
              timeZone,
              now,
            })
          ) : (
            <div className="chat-frame">
              <ListPane
                inbox={inbox}
                routes={routes}
                sections={sections}
                section={section}
                chooseSection={showSection}
                working={working}
                team={listedTeam}
                choose={chooseWorkspace}
                draft={drafting ? draft : undefined}
                pinned={unlisted}
                current={current}
                readOlder={readOlder}
                olderFailed={olderFailed}
                previousDays={previousDays}
                showPreviousDays={
                  own(line) ? (shown) => showPreviousOn(shown ? today : undefined) : undefined
                }
                reach={reach}
                show={show}
                open={open ?? group}
                typing={inbox.typing.writing}
                timeZone={timeZone}
                now={now}
                select={select}
                warm={warm}
                openGroup={openGroup}
                done={done}
                doneGroup={doneGroup}
              />
              {pane.kind === 'draft' ? (
                <GroupDraft
                  workspaces={working}
                  timeZone={timeZone}
                  drafts={drafts}
                  picks={picks}
                  pick={setPicks}
                  back={closed}
                  drafted={setDraft}
                  sent={sentGroup}
                />
              ) : pane.kind === 'group' ? (
                <GroupPane
                  key={pane.id}
                  id={pane.id}
                  listed={listedGroup}
                  workspaces={inbox.workspaces}
                  phone={layout === 'phone'}
                  docked={docked}
                  drafts={drafts}
                  seen={seenGroup}
                  changed={changed}
                  timeZone={timeZone}
                  now={now}
                  show={showGroup}
                  readAfresh={refresh}
                  back={closed}
                  closed={closed}
                  next={next}
                  reply={(entry) => {
                    if (entry.conversationId) select(entry.conversationId);
                  }}
                  open={(person) => {
                    const target = memberTarget(person);
                    if (target) go(target);
                  }}
                />
              ) : pane.kind === 'conversation' ? (
                <ConversationPane
                  key={pane.id}
                  gifs={own(line) && hasFeature(view, 'communications.gifs')}
                  id={pane.id}
                  listed={current}
                  conversations={inbox.conversations}
                  workspaces={inbox.workspaces}
                  texting={inbox.texting}
                  phone={layout === 'phone'}
                  docked={docked}
                  kept={kept}
                  drafts={drafts}
                  seen={seen}
                  reads={reads}
                  typing={inbox.typing.writing}
                  me={user}
                  timeZone={timeZone}
                  now={now}
                  show={show}
                  readAfresh={refresh}
                  back={closed}
                  closed={closed}
                  openGroup={openGroup}
                  todays={todays.read}
                  open={go}
                  next={next}
                />
              ) : (
                <section className="pane-thread" aria-label="Conversation" />
              )}
            </div>
          )}
          {layout === 'phone' && !reading && compose}
        </div>
        {updating.length > 0 && (
          <UpdateSlack
            workspaces={updating}
            busy={returned.busy}
            close={texting ? () => showSection('messaging') : undefined}
          />
        )}
        {composing && (
          <NewMessage
            workspaces={working}
            hasPhone={hasPhone}
            reach={reach}
            group={startGroup}
            close={() => setComposing(false)}
          />
        )}
      </Shown>
    </div>
  );
}
