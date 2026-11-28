import { useNewDemoRequests } from '../../api/client.js';

/**
 * How often the count is asked for again, in ms. On the page itself it also follows the list,
 * which is read more often and makes it anew each time.
 */
const POLL_MS = 60_000;

/** How many requests wait on the owner, beside the page's name in the sidebar. */
export function NewClientsCount(_: { active: boolean }) {
  const { data: waiting = 0 } = useNewDemoRequests(POLL_MS);
  return waiting > 0 ? (
    <span className="client-count" aria-label={`${waiting} new`}>
      {waiting}
    </span>
  ) : null;
}
