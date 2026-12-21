import { DataState } from '../../../../../core/shell/frontend/ui/index.js';
import { useVaultStats } from '../../../api/client.js';
import './guide.css';

export function Statistics({ revision }: { revision: number }) {
  const { data, error, refresh } = useVaultStats(revision);
  return (
    <DataState data={data} error={error} retry={refresh}>
      {({ mine, opened, withoutHints, best, hints }) => (
        <div>
          <dl className="vault-counts">
            {[
              ['Streak', mine.streak],
              ['Best streak', mine.bestStreak],
              ['Played', mine.played],
              ['Points', mine.points],
            ].map(([label, value]) => (
              <div key={label}>
                <dt>{label}</dt>
                <dd>{value}</dd>
              </div>
            ))}
          </dl>
          <dl className="vault-stats">
            {[
              ['Vaults opened', opened],
              ['Success rate', mine.played ? Math.round((100 * opened) / mine.played) + '%' : '—'],
              ['Without hints', withoutHints],
              ['Best solve', best === null ? '—' : best + (best === 1 ? ' attempt' : ' attempts')],
              ['Hints used', hints],
            ].map(([label, value]) => (
              <div key={label}>
                <dt>{label}</dt>
                <dd>{value}</dd>
              </div>
            ))}
          </dl>
        </div>
      )}
    </DataState>
  );
}
