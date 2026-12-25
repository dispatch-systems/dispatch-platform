import { useCallback } from 'react';
import type { Communications } from '../../api/index.js';
import { useLine } from '../line.js';
import { useFound } from '../shared/useFound.js';
import { latestFirst } from './inbox.js';
import { listedIn, sectionNamed, type Section } from './sections.js';

/**
 * The conversations Search finds by what's typed, while something is, and what they were found by,
 * as those of what was typed before stay until the next come: the section's own, and in Recents
 * those of each other section it lists that the DSP has, the latest written in first.
 */
export function useSearch(
  inbox: Communications,
  section: Section,
  team: string | undefined,
  typed: string,
) {
  const { texting } = useLine();
  const searched = listedIn(section)
    .filter((each) => each === section || sectionNamed(each).offered(inbox))
    .join(' ');
  const search = useCallback(
    () =>
      Promise.all(
        searched
          .split(' ')
          .map((each) =>
            texting.searchConversations(typed, sectionNamed(each as Section).listing(team)),
          ),
      ).then((found) => ({
        typed,
        conversations:
          found.length > 1
            ? found.flatMap((each) => each.conversations).sort(latestFirst)
            : found[0]!.conversations,
      })),
    [texting, typed, searched, team],
  );
  return useFound(typed ? search : undefined, `${section} ${team ?? ''}`, inbox.revision, 200);
}
