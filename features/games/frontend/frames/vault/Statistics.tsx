import { DataState } from '../../../../../core/shell/frontend/ui/index.js';
import { useGameStats } from '../../../api/client.js';
import type { VaultStats } from '../../../api/generated/VaultStats.js';
import { DailyStatistics } from '../../game/DailyStatistics.js';

export function Statistics({ revision }: { revision: number }) {
  const { data, error, refresh } = useGameStats<VaultStats>('vault', revision);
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
