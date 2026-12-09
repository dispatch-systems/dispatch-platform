import type { DspView } from '../../../core/accounts/api/index.js';
import { DataState, Header } from '../../../core/shell/frontend/ui/index.js';
import { useAutomationsSummary } from '../api/client.js';

export function AutomationsPage(_: { view: DspView }) {
  const { data, error, refresh } = useAutomationsSummary();
  return (
    <>
      <Header title="Automations" />
      <DataState data={data} error={error} retry={refresh}>
        {/* TODO(scaffold): what the page shows of its summary, as (summary) => … */}
        {() => null}
      </DataState>
    </>
  );
}
