import { useCallback, useMemo, useRef } from 'react';
import { SlidersHorizontal, SquarePen } from 'lucide-react';
import type { DspView } from '../../../../core/accounts/api/index.js';
import { markGroupDone } from '../../api/client.js';
import { finishSlack } from '../../../slack/api/client.js';
import { useSlackReturn } from '../../../slack/frontend/index.js';
import { ErrorBox, Header, Loading } from '../../../../core/shell/frontend/ui/index.js';
import { navigate, settingsHash } from '../../../../core/shell/frontend/runtime/navigation.js';
import { can } from '../../../../core/shell/frontend/runtime/permissions.js';
import { hasFeature } from '../../../../core/shell/frontend/runtime/features.js';
import { useCoversBar } from '../../../../core/shell/frontend/runtime/fills.js';
import { prefetchRouteData } from '../../../../core/shell/frontend/runtime/route-prefetch.js';
import { settingsPage } from '../../../../core/shell/frontend/runtime/slots.js';
import { dockAt, pageLook, Shown, useDisplay } from '../display/display.js';
import { nextWaiting, rows, waitingIn, type Row } from '../inbox/inbox.js';
import { lists, mixes, sectionNamed } from '../inbox/sections.js';
import { rowTarget } from '../todays-routes/todays-routes.js';
import { draftsOf } from '../conversations/drafts.js';
import { memberTarget } from '../slack/members.js';
import { ConversationPane } from '../conversations/ConversationPane.js';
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
import { lineReadsOf } from '../inbox/line-reads.js';
import { useInbox } from '../inbox/useInbox.js';
import type { OpenPane } from '../shared/open-pane.js';
import { useDone } from '../shared/useDone.js';
import { useFirstOpened } from './useFirstOpened.js';
import { useGroupDraft } from './useGroupDraft.js';
import { useLayout } from './useLayout.js';
import { useOpenedPane } from './useOpenedPane.js';
import { useNow } from './useNow.js';
import { usePreviousDays } from './usePreviousDays.js';
import { useRemembered } from './useRemembered.js';
import { useSections } from './useSections.js';
import { useShortcuts } from './useShortcuts.js';
import { useWarmFirst } from './useWarmFirst.js';
import { useTodaysRoutes } from '../todays-routes/useTodaysRoutes.js';
import { DISPATCH_PHONE, keptAt, Line, own, useLine, type TextingLine } from '../line.js';
import { ViewToggle, type RoutesView } from '../todays-routes/ViewToggle.js';

// Composes inbox and conversation reads and text drafts, kept outside the page, and the selected
// pane, of a line: Dispatch Phone's own, or another feature's, on its own page.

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
  const [chosenView, chooseView] = useRemembered('routes-view', remembered, user);
  const { sectionsOf, chooseSection } = useSections(view.dsp.id, remembered, user);
  const lineReads = useMemo(
    () => lineReadsOf(line, view.dsp.id, user, timeZone),
    [line, view.dsp.id, user, timeZone],
  );
  // Of the workspace chosen while a section of workspaces shows, as Slack is; else of every one.
  const {
    inbox,
    caughtUp,
    team,
    changed,
    error,
    refresh,
    show,
    showGroup,
    readOlder,
    olderFailed,
  } = useInbox(
    lineReads,
    chosen,
    (read, caughtUp) => sectionNamed(sectionsOf(read, caughtUp).section).workspaces,
  );
  // The conversations read, kept so each opens at once once read, and read before they're opened.
  const reads = lineReads.conversations;
  const warm = useCallback((id: string) => reads.warm(id), [reads]);
  const texting = Boolean(inbox?.texting);
  const hasPhone = Boolean(inbox?.phones.length);
  const { sections, section } = sectionsOf(inbox, caughtUp);
  const model = sectionNamed(section);
  const shows = VIEWS[section];
  // Read while Today's Routes or Recents, which lists its conversations, shows.
  const todays = useTodaysRoutes(
    sections.includes('routes') && lists(section, 'routes'),
    caughtUp,
    changed,
    inbox,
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
  } = useOpenedPane({
    phone: layout === 'phone',
    inbox,
    caughtUp,
    section,
    sections,
    choose,
    chooseSection,
  });
  const groupDraft = useGroupDraft({ showGroup, openGroup });
  const drafts = useMemo(() => draftsOf(view.dsp.id, user), [view.dsp.id, user]);
  const now = useNow();
  const { previousDays, showPreviousDays } = usePreviousDays(remembered, user, timeZone, now);
  // Choosing the board leaves what's open for it.
  const chooseRoutesView = (next: RoutesView) => {
    chooseView(next);
    if (next === 'board') closed();
  };
  const working = inbox?.workspaces.filter((workspace) => workspace.on) ?? [];
  const listedTeam = model.workspaces ? team : undefined;
  const shownRows = inbox ? rows(inbox, section, listedTeam, shows.read?.(todays.groups)) : [];
  // Today's Routes as a board across the page, as the member chose, but one pane at a time, and
  // while nothing is open: what opens, from a row, a link or a chip, shows in the list, and the
  // board comes back once nothing is.
  const routesView: RoutesView = chosenView === 'board' ? 'board' : 'list';
  const boardable = layout !== undefined && layout !== 'phone';
  const board = shows.board !== undefined && routesView === 'board' && boardable && !reading;
  // The first listed with a conversation, but none Previous days hides.
  const firstShown =
    mixes(section) && !previousDays
      ? shownRows.find((each) => !beforeToday(each.row, { timeZone, now }))
      : shownRows[0];
  const firstRoute = shows.first?.(todays.groups);
  const first: Row | undefined = shows.first
    ? firstRoute && { kind: 'conversation', row: firstRoute }
    : firstShown;
  // Opened by itself only from the list as it is now: as the page was left, its first may since be
  // answered, or another have written.
  const busy = Boolean(reading) || board || !caughtUp;
  useFirstOpened({ first, busy, layout, select, openGroup });
  useWarmFirst(reads, shownRows, changed);
  // Once what's open is answered, Next waiting opens the one waiting longest of those shown.
  const waitingNext = nextWaiting(shownRows, open ?? group);
  const openNext =
    waitingNext &&
    (() =>
      waitingNext.kind === 'group' ? openGroup(waitingNext.row.id) : select(waitingNext.row.id));
  useShortcuts(page, layout !== undefined && layout !== 'phone');
  // While Slack shows: each update brings the workspaces as they are, so it goes once Slack is
  // updated.
  const updating =
    manages && model.workspaces ? (inbox?.workspaces.filter((each) => each.needsUpdate) ?? []) : [];
  // Done on a row, as Done in what's open.
  const done = useDone({
    show,
    save: (conversation) => line.texting.markDone(conversation.id, conversation.last),
    readAfresh: refresh,
  });
  const doneGroup = useDone({
    show: showGroup,
    save: (listed) => markGroupDone(listed.id, listed.last),
    readAfresh: refresh,
  });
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
    groups: todays.groups,
    read: { routes: todays.read?.value, error: todays.error, retry: todays.refresh },
    choose: (row) => go(rowTarget(row)),
    driver: current?.driverId,
    view: boardable ? { shown: 'list', choose: chooseRoutesView } : undefined,
  };
  const openPane: OpenPane = {
    workspaces: inbox?.workspaces ?? [],
    narrow: layout === 'phone' || layout === 'narrow',
    docked,
    drafts,
    timeZone,
    now,
    readAfresh: refresh,
    back: closed,
    next: openNext,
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
                changed={changed}
                routes={routes}
                sections={sections}
                section={section}
                chooseSection={showSection}
                working={working}
                team={listedTeam}
                choose={chooseWorkspace}
                draft={drafting ? groupDraft.draft : undefined}
                pinned={unlisted}
                current={current}
                readOlder={readOlder}
                olderFailed={olderFailed}
                previousDays={previousDays}
                showPreviousDays={showPreviousDays}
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
                  picks={groupDraft.picks}
                  pick={groupDraft.setPicks}
                  back={closed}
                  drafted={groupDraft.setDraft}
                  sent={groupDraft.sent}
                />
              ) : pane.kind === 'group' ? (
                <GroupPane
                  key={pane.id}
                  {...openPane}
                  id={pane.id}
                  listed={listedGroup}
                  seen={seenGroup}
                  changed={changed}
                  show={showGroup}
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
                  {...openPane}
                  gifs={own(line) && hasFeature(view, 'communications.gifs')}
                  id={pane.id}
                  listed={current}
                  conversations={inbox.conversations}
                  texting={inbox.texting}
                  kept={kept}
                  seen={seen}
                  reads={reads}
                  typing={inbox.typing.writing}
                  me={view.acting}
                  show={show}
                  openGroup={openGroup}
                  todays={todays.read}
                  open={go}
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
