import { useEffect, useRef, useState } from 'react';
import type { Job } from '../../../core/collection/api/index.js';
import { useCollectionUpdates } from '../../../core/collection/frontend/live-collection.js';
import { cancelDvicJob, collectDvic, useDvicStatus } from '../api/client.js';
import { ApiError } from '../../../core/shell/frontend/runtime/api.js';
import { useAction } from '../../../core/shell/frontend/runtime/useAction.js';
import { performancePolicy } from '../../../core/shell/frontend/lib/performance-policy.js';
import { randomId } from '../../../core/shell/frontend/lib/random-id.js';

const activeJob = (job: Job) => ['queued', 'running', 'waiting_verification'].includes(job.status);

/** DVIC's collection status, the run in progress, and starting or cancelling one. */
export function useDvicSync() {
  // A DVIC run is announced as it ends, wherever it started; while one runs, its status is
  // still read every few seconds, since its progress isn't announced.
  useCollectionUpdates();
  const [collecting, setCollecting] = useState(false);
  const status = useDvicStatus(
    collecting ? performancePolicy.activeCollectionPollMs : performancePolicy.recoveryPollMs,
  );
  const [pending, setPending] = useState<Job>();
  // A retry keeps its request's id, so a lost reply can't queue it twice; another week is
  // another request.
  const request = useRef<{ id: string; viewing: string } | null>(null);
  const jobs = status.data?.jobs ?? [];
  // The run started here shows until the list has it. The list keeps the newest runs alone, so
  // one it had and no longer has ended long ago.
  if (pending && jobs.some((job) => job.id === pending.id)) setPending(undefined);
  const running = jobs.find(activeJob) ?? (pending && activeJob(pending) ? pending : undefined);
  const active = Boolean(running);
  useEffect(() => setCollecting(active), [active]);
  const sync = useAction(
    async (viewing: string) => {
      if (request.current?.viewing !== viewing) request.current = { id: randomId(), viewing };
      const job: Job = await collectDvic(request.current.id, viewing).catch((cause) => {
        if (cause instanceof ApiError && cause.code === 'connection_required')
          throw new Error('Connect Cortex in Settings → Connections before syncing DVIC.');
        throw cause;
      });
      request.current = null;
      setPending(job);
      status.refresh();
    },
    { inline: true },
  );
  const cancel = useAction(
    async () => {
      if (!running) return;
      await cancelDvicJob(running.id);
      status.refresh();
    },
    { inline: true },
  );
  return { status, running, newest: jobs[0], sync, cancel };
}
