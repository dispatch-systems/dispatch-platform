import { wordedApi } from '../../../core/shell/frontend/runtime/api.js';
import { useCachedData } from '../../../core/shell/frontend/runtime/data-reads.js';
import { prefetchData } from '../../../core/shell/frontend/runtime/prefetch.js';
import type { DriverMatch, GivenRole, PeopleSource, Person, PersonDetails } from './index.js';

// Driver Match's endpoints, as its page calls them. A decision answers with nothing: the page
// reads itself again.

const driverMatch = '/api/dsp/driver-match';
// Only its own screens raise these, so their words load with them.
const api = wordedApi({
  person_changed: 'This person changed in another session. Refresh Driver Match and try again.',
  person_single_id: 'This person has only one ID, so there is nothing to split off.',
  person_code_unavailable: 'Dispatch could not give the new person a code. Try again.',
});
/** Everyone still there with a Driver Match code, and the questions waiting. */
export const useDriverMatch = () => useCachedData<DriverMatch>(driverMatch);
const left = `${driverMatch}/left`;
/** Everyone who has left, read only while they are `wanted`. */
export const usePeopleLeft = (wanted = true) => useCachedData<Person[]>(wanted ? left : '');
/** Reads them ahead, as what shows them is pointed at. */
export const warmPeopleLeft = () => prefetchData([left], { priority: true });
const personPath = (code: string) => `${driverMatch}/people/${encodeURIComponent(code)}`;
export const usePersonDetails = (code: string) => useCachedData<PersonDetails>(personPath(code));
/** `code`'s IDs move to `into`, whose code both keep from then on. */
export const mergePeople = (code: string, into: string) =>
  api(`${driverMatch}/merge`, { code, into });
/** One of `code`'s IDs moves to a new person. */
export const splitOff = (code: string, source: PeopleSource, id: string) =>
  api(`${driverMatch}/split`, { code, source, id });
/** One of `code`'s IDs a match joined is theirs. */
export const confirmLink = (code: string, source: PeopleSource, id: string) =>
  api(`${driverMatch}/confirm`, { code, source, id });
export const keepApart = (code: string, other: string) =>
  api(`${driverMatch}/apart`, { code, other });
/** `code` is given `role`, or with `null` has theirs from their sources again. */
export const giveRole = (code: string, role: GivenRole | null) =>
  api(`${driverMatch}/role`, { code, role });
/** A phone number someone added to `code` is taken off them. */
export const removePhone = (code: string, phone: string) =>
  api(`${driverMatch}/phones/remove`, { code, phone });
