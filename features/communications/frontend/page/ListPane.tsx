import { useState } from 'react';
import type { Communications, CommunicationsWorkspace, Conversation } from '../../api/index.js';
import { SearchInput } from '../../../../core/shell/frontend/ui/index.js';
import type { Target } from '../conversations/target.js';
import { ConversationList } from '../inbox/ConversationList.js';
import type { Listing } from '../inbox/listing.js';
import { waitingIn, type Row } from '../inbox/inbox.js';
import { groupsSection, lists, sectionNamed, type Section } from '../inbox/sections.js';
import type { Changed } from '../inbox/line-reads.js';
import { useSearch } from '../inbox/useSearch.js';
import { Count } from '../shared/Count.js';
import { ListScroll } from '../shared/ListScroll.js';
import { Segments } from '../shared/Segments.js';
import type { Draft } from '../slack/groups/GroupDraft.js';
import { WorkspacePicker } from '../slack/WorkspacePicker.js';
import { VIEWS, type ListContext, type RoutesShown } from './section-views.js';
import { Sections } from './Sections.js';
import './list-pane.css';

// The list beside the conversation: its sections, while there are two or more; in a section of
// workspaces, which it shows, with two or more where Communications works; Search, and what the
// section shows beside it; and Messages, the conversations, or Contacts, whom the section can
// reach while it can, whichever Search searches; or the section's own rows, as Today's Routes'
// (each section's model and view: inbox/sections.ts, section-views.tsx).

export function ListPane({
  inbox,
  changed,
  sections,
  section,
  chooseSection,
  working,
  team,
  choose,
  draft,
  pinned,
  current,
  readOlder,
  olderFailed,
  previousDays,
  showPreviousDays,
  reach,
  show,
  routes,
  ...listing
}: Listing & {
  inbox: Communications;
  /** What the latest update changed. */
  changed: Changed;
  /** Today's Routes as the page reads it. */
  routes: RoutesShown;
  /** The list's sections, and the one shown. */
  sections: readonly Section[];
  section: Section;
  chooseSection: (section: Section) => void;
  /** The workspaces Communications works in. */
  working: readonly CommunicationsWorkspace[];
  /** The workspace chosen, in a section of workspaces. */
  team?: string;
  choose: (team?: string) => void;
  /** The message being written to a group, while it is. */
  draft?: Draft;
  /** What's open, while the list doesn't show it. */
  pinned?: Row;
  /** The conversation open, as last read. */
  current?: Conversation;
  readOlder: (section: Section) => void;
  /** Whether the latest read of older ones failed. */
  olderFailed: boolean;
  /** Whether Recents shows the days before today. */
  previousDays: boolean;
  showPreviousDays?: (shown: boolean) => void;
  /** Opens the conversation with a contact, or starts one. */
  reach: (target: Target) => Promise<void>;
  /** Shows a conversation as the page's own writes left it. */
  show: (conversation: Conversation) => void;
}) {
  const [contacting, setContacts] = useState(false);
  const [typed, setTyped] = useState('');
  const name = typed.trim();
  const model = sectionNamed(section);
  const view = VIEWS[section];
  // How many wait, in each section and in each workspace: every conversation waiting is listed,
  // those under a group too.
  const waits = waitingIn(inbox);
  const inWorkspace = new Map<string, number>();
  for (const conversation of inbox.conversations)
    if (conversation.state === 'waiting' && conversation.teamId)
      inWorkspace.set(conversation.teamId, (inWorkspace.get(conversation.teamId) ?? 0) + 1);
  const waiting = model.workspaces && team ? (inWorkspace.get(team) ?? 0) : waits[section];
  const context: ListContext = {
    inbox,
    typed: name,
    team,
    working,
    current,
    reach,
    show,
    routes,
    ...listing,
  };
  const reachable = view.contacts?.(context);
  const contacts = contacting && reachable !== undefined;
  const search = useSearch(inbox, section, team, contacts ? '' : name);
  return (
    <section className="pane-list" aria-label={contacts ? 'Contacts' : 'Conversations'}>
      <div className="list-tools">
        {sections.length > 1 && (
          <Sections sections={sections} section={section} waiting={waits} choose={chooseSection} />
        )}
        {model.workspaces && working.length > 1 && (
          <WorkspacePicker
            workspaces={working}
            team={team}
            waiting={{ all: waits[section], in: inWorkspace }}
            choose={choose}
          />
        )}
        <div className="tools-row">
          <SearchInput
            label={contacts ? 'Search contacts' : 'Search'}
            placeholder={contacts ? 'Search contacts' : 'Search'}
            value={typed}
            onChange={setTyped}
          />
          {view.tools?.(context)}
        </div>
        {reachable !== undefined && (
          <Segments
            label="Show"
            value={contacts ? 'contacts' : 'messages'}
            onChange={(value) => setContacts(value === 'contacts')}
            items={[
              [
                'messages',
                <>
                  Messages
                  <Count waiting={waiting} />
                </>,
              ],
              ['contacts', 'Contacts'],
            ]}
          />
        )}
      </div>
      <ListScroll
        shows={[contacts, section, team, name, search.found?.typed, previousDays].join()}
        news={[changed, routes.read.routes, search.found]}
      >
        {contacts ? (
          reachable
        ) : view.rows && !name ? (
          view.rows(context)
        ) : (
          <ConversationList
            inbox={inbox}
            section={section}
            team={team}
            typed={name}
            search={search}
            waiting={waiting}
            draft={lists(section, groupsSection) ? draft : undefined}
            pinned={pinned}
            read={view.read?.(routes.groups)}
            below={view.below?.(routes.groups)}
            readOlder={() => readOlder(section)}
            olderFailed={olderFailed}
            previousDays={previousDays}
            showPreviousDays={showPreviousDays}
            {...listing}
          />
        )}
      </ListScroll>
    </section>
  );
}
