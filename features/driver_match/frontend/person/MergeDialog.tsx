import { useState } from 'react';
import type { Person } from '../../api/index.js';
import { mergePeople, usePeopleLeft } from '../../api/client.js';
import { useAction } from '../../../../core/shell/frontend/runtime/useAction.js';
import { found, left, roleLabel, searchTerms } from '../driver-match.js';
import {
  DataState,
  ErrorBox,
  Modal,
  SearchInput,
} from '../../../../core/shell/frontend/ui/index.js';
import { Face } from '../parts/Face.js';

/** Chooses who else is this person: their IDs move here, and their code leads here. */
export function MergeDialog({
  person,
  people,
  onClose,
}: {
  person: Person;
  /** Everyone the page opened with: those who have left are read here, after them. */
  people: Person[];
  onClose: () => void;
}) {
  const [query, setQuery] = useState('');
  const [chosen, setChosen] = useState('');
  const merge = useAction((other: Person) => mergePeople(other.code, person.code), {
    inline: true,
    success: (other) => `${other.name} and ${person.name} are now one person`,
  });
  const gone = usePeopleLeft();
  const everyone = [...people.filter((other) => !left(other)), ...(gone.data ?? [])];
  const options = everyone
    .filter((other) => other.code !== person.code && found(searchTerms(other), query))
    .slice(0, 8);
  // Only someone listed can be merged: a search that hides who was chosen leaves no one to merge.
  const other = options.find((p) => p.code === chosen);
  return (
    <Modal title={`Merge with ${person.name}`} onClose={onClose}>
      <SearchInput
        label="Search people"
        placeholder="Search name, code or ID"
        value={query}
        onChange={setQuery}
      />
      <div className="driver-merge-list" role="radiogroup" aria-label="People">
        <DataState
          data={options.length || gone.data ? options : undefined}
          error={gone.error}
          retry={gone.refresh}
        >
          {() =>
            options.length ? (
              options.map((option) => (
                <label key={option.code}>
                  <input
                    type="radio"
                    name="driver-merge"
                    checked={chosen === option.code}
                    onChange={() => setChosen(option.code)}
                  />
                  <Face person={option} />
                  <span className="driver-person">
                    <strong>{option.name}</strong>
                    <small>
                      {option.code} · {roleLabel(option)}
                    </small>
                  </span>
                </label>
              ))
            ) : (
              <p className="muted">No one else matches that search.</p>
            )
          }
        </DataState>
      </div>
      <ErrorBox message={merge.error} />
      <div className="form-actions">
        <button onClick={onClose}>Cancel</button>
        <button
          className="primary"
          disabled={!other || merge.busy}
          onClick={async () => {
            if (other && (await merge.run(other))) onClose();
          }}
        >
          Merge
        </button>
      </div>
    </Modal>
  );
}
