import { failureText } from '../../../core/collection/frontend/failures.js';
import { ErrorBox } from '../../../core/shell/frontend/ui/index.js';
import type { useDvicSync } from './useDvicSync.js';

/** The run in progress, and what failed: reading the status, starting or cancelling, the last run. */
export function SyncState({
  collection: { status, running, newest, sync, cancel },
  canCollect,
}: {
  collection: ReturnType<typeof useDvicSync>;
  canCollect: boolean;
}) {
  return (
    <>
      <ErrorBox message={status.error} />
      <ErrorBox message={sync.error} />
      <ErrorBox message={cancel.error} />
      {status.error && <button onClick={status.refresh}>Retry collection status</button>}
      {running && (
        <div className="dvic-sync-state" role="status">
          <span>
            {running.status === 'waiting_verification'
              ? 'Cortex needs verification in Connections.'
              : running.status === 'queued'
                ? 'DVIC sync queued'
                : running.message || 'Collecting DVIC reports…'}
          </span>
          {canCollect && (
            <button disabled={cancel.busy} onClick={() => void cancel.run()}>
              Cancel sync
            </button>
          )}
        </div>
      )}
      {!running && newest?.status === 'failed' && (
        <ErrorBox
          message={
            'Last sync failed: ' +
            (newest.error ? failureText(newest.error, 'Cortex') : newest.message)
          }
        />
      )}
    </>
  );
}
