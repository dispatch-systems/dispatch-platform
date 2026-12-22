import { DataState } from '../../../../../core/shell/frontend/ui/index.js';
import { useVaultStats } from '../../../api/client.js';
import { DailyStatistics } from '../../game/DailyStatistics.js';

export function Statistics({ revision }: { revision: number }) {
  const { data, error, refresh } = useVaultStats(revision);
  return (
    <DataState data={data} error={error} retry={refresh}>
      {({ mine, opened, withoutHints, best, hints }) => (
        <DailyStatistics
          mine={mine}
          solved={opened}
          label="Vaults opened"
          rows={[
            ['Without hints', withoutHints],
            ['Best solve', best === null ? '—' : best + (best === 1 ? ' attempt' : ' attempts')],
            ['Hints used', hints],
          ]}
        />
      )}
    </DataState>
  );
}
