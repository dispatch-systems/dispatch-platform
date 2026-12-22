import assert from 'node:assert/strict';
import { type fixture, until } from '../../../shell/tests/support/support.js';

type Client = Awaited<ReturnType<Awaited<ReturnType<typeof fixture>>['client']>>;

/**
 * Waits until the job `id`, in the list `client` reads at `path`, ends: succeeded, failed or
 * cancelled. Answers it as it ended.
 */
export async function jobEnded(client: Client, path: string, id: string, timeout?: number) {
  let job: any;
  await until(async () => {
    job = (await client.read(path)).find((each: { id: string }) => each.id === id);
    return ['succeeded', 'failed', 'cancelled'].includes(job?.status);
  }, timeout);
  return job;
}
/** Waits until that job ends, which it asserts succeeded. Answers it. */
export async function jobSucceeded(client: Client, path: string, id: string, timeout?: number) {
  const job = await jobEnded(client, path, id, timeout);
  assert.equal(job.status, 'succeeded', JSON.stringify(job));
  return job;
}

/**
 * Collects `collection` now as `client`, as Collect now on Settings' Collectors page does, and
 * waits until its run ends, which it asserts succeeded. Answers the jobs it queued.
 */
export async function collectNow(
  client: Client,
  collection: string,
  requestId: string,
  timeout?: number,
) {
  const queued = await client.post(`/api/dsp/collectors/${collection}/collect`, {
    collects: collection,
    requestId,
  });
  assert.equal(queued.status, 202, queued.body);
  let shown: { running: boolean; lastRun: { status: string } | null } | undefined;
  await until(async () => {
    shown = (await client.read('/api/dsp/collectors')).collections.find(
      (each: { collection: string }) => each.collection === collection,
    );
    return !shown!.running;
  }, timeout);
  assert.equal(shown!.lastRun?.status, 'succeeded', JSON.stringify(shown!.lastRun));
  return queued.value;
}
