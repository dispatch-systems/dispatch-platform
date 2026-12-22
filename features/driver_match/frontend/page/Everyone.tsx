import { useDeferredValue, useMemo, useState } from 'react';
import type { LeftCounts, PeopleSource, Person } from '../../api/index.js';
import { usePeopleLeft, warmPeopleLeft } from '../../api/client.js';
import { useUpdateState } from '../../../../core/shell/frontend/runtime/navigation-state.js';
import { useTableState } from '../../../../core/shell/frontend/runtime/useTableState.js';
import { DataState, Empty, SearchInput } from '../../../../core/shell/frontend/ui/index.js';
import {
  found,
  peopleFilters,
  searchTerms,
  shows,
  showsLeft,
  type PeopleFilter,
} from '../driver-match.js';
import { PeopleTable } from './PeopleTable.js';
import { PersonCard } from './PersonCard.js';
import type { View } from './view.js';

/** How many cards show before more are asked for: whole rows, two to eight across. */
const PAGE = 48;

/**
 * Everyone, by what they do or a source lacking them, and found by search: a row each, or a card
 * each.
 */
export function Everyone({
  people,
  left,
  sources,
  queued,
  view,
  today,
  onOpen,
  onCheck,
}: {
  /** Those still there, and whoever a question names. */
  people: Person[];
  /** How many have left, who are read once a filter shows them. */
  left: LeftCounts;
  sources: readonly PeopleSource[];
  /** Who a question waits on, by code. */
  queued: ReadonlySet<string>;
  view: View;
  today: string;
  onOpen: (code: string) => void;
  onCheck: (code: string) => void;
}) {
  const [query, setQuery] = useUpdateState('driver-match-query', '');
  const [filter, setFilter] = useUpdateState<PeopleFilter>('driver-match-people', 'all');
  const [shown, setShown] = useState(PAGE);
  const list = useTableState('driver-match-list');
  // A new filter or search starts from the first of them.
  const restart = () => {
    setShown(PAGE);
    list.setPage(0);
  };
  const gone = usePeopleLeft(showsLeft(filter));
  const among = showsLeft(filter) ? gone.data : people;
  // What each filter would show, counted once per answer, and what a search reads.
  const counts = useMemo(
    () =>
      Object.fromEntries(
        peopleFilters.map(([key]) => [
          key,
          showsLeft(key) ? left[key] : people.filter((p) => shows(key, p, sources)).length,
        ]),
      ) as Record<PeopleFilter, number>,
    [people, left, sources],
  );
  const searchable = useMemo(
    () => among?.map((person) => ({ person, terms: searchTerms(person) })) ?? [],
    [among],
  );
  const deferredQuery = useDeferredValue(query);
  const searching = query !== deferredQuery;
  const listed = useMemo(
    () =>
      searchable
        .filter(
          ({ person, terms }) => shows(filter, person, sources) && found(terms, deferredQuery),
        )
        .map(({ person }) => person),
    [searchable, filter, sources, deferredQuery],
  );
  return (
    <section aria-label="People">
      <div className="driver-tools">
        <div className="driver-filters" role="group" aria-label="Show">
          {peopleFilters.map(([key, text]) => (
            <button
              key={key}
              aria-pressed={filter === key}
              onPointerEnter={showsLeft(key) ? warmPeopleLeft : undefined}
              onFocus={showsLeft(key) ? warmPeopleLeft : undefined}
              onClick={() => {
                setFilter(key);
                restart();
              }}
            >
              {text}
              <span>{counts[key]}</span>
            </button>
          ))}
        </div>
        <SearchInput
          label="Search people"
          placeholder="Search"
          value={query}
          onChange={(value) => {
            setQuery(value);
            restart();
          }}
        />
      </div>
      {people.length + left.former + left.offboarded === 0 ? (
        <Empty title="No one to match yet" />
      ) : (
        <DataState data={among} error={gone.error} retry={gone.refresh}>
          {() =>
            listed.length === 0 ? (
              <Empty title="No matching people" />
            ) : view === 'list' ? (
              <div aria-busy={searching} inert={searching}>
                <PeopleTable
                  people={listed}
                  sources={sources}
                  queued={queued}
                  state={list}
                  today={today}
                  onOpen={onOpen}
                  onCheck={onCheck}
                />
              </div>
            ) : (
              <ul className="driver-cards" aria-busy={searching} inert={searching}>
                {listed.slice(0, shown).map((person) => (
                  <PersonCard
                    key={person.code}
                    person={person}
                    sources={sources}
                    queued={queued.has(person.code)}
                    onOpen={onOpen}
                    onCheck={onCheck}
                  />
                ))}
              </ul>
            )
          }
        </DataState>
      )}
      {view === 'cards' && listed.length > shown && (
        <button className="driver-more" onClick={() => setShown(shown + PAGE)}>
          Show more
        </button>
      )}
    </section>
  );
}
