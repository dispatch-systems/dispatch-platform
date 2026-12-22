import { DataState } from '../../../../../core/shell/frontend/ui/index.js';
import { useCategoryStats } from '../../../api/client.js';
import { DailyStatistics } from '../../game/DailyStatistics.js';

export function Statistics({ revision }: { revision: number }) {
  const { data, error, refresh } = useCategoryStats(revision);
  return (
    <DataState data={data} error={error} retry={refresh}>
      {({ mine, solved, perfect, hardestFirst }) => (
        <DailyStatistics
          mine={mine}
          solved={solved}
          label="Puzzles solved"
          rows={[
            ['Perfect games', perfect],
            ['Hardest group first', hardestFirst],
          ]}
        />
      )}
    </DataState>
  );
}
