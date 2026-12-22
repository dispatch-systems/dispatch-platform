import { collectNow } from '../../../../core/collection/tests/support/collect.js';
import type { fixture } from '../../../../core/shell/tests/support/support.js';
import { connectCortex } from '../../../../collectors/cortex/tests/support/connect.js';

type App = Awaited<ReturnType<typeof fixture>>;
type Client = Awaited<ReturnType<App['client']>>;

/**
 * Collects Northline's roster from the Cortex fixture as `owner`, who connects Cortex and gives
 * the DSP its abbreviation first, and waits until it is in. Answers the DSP.
 */
export async function collectRoster(owner: Client) {
  const north = await connectCortex(owner);
  await collectNow(owner, 'associates', 'roster');
  return north;
}
