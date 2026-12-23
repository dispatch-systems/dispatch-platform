import { lazy, Suspense, useEffect } from 'react';
import type { DspView } from '../../../core/accounts/api/index.js';
import {
  pushHashQuery,
  replaceHashQuery,
  useHashQuery,
} from '../../../core/shell/frontend/runtime/navigation.js';
import { DataState, Header } from '../../../core/shell/frontend/ui/index.js';
import { useGamesLibrary } from '../api/client.js';
import { useRollover } from './game/rollover.js';
import { folderOf, Library } from './Library.js';
import './games.css';

// Defer frame controls, guides and results until a game opens.
const loadPlaying = () => import('./Playing.js');
const Playing = lazy(loadPlaying);

/** The game the address names as open, `?game=<id>`. */
const opened = (query: URLSearchParams) => query.get('game') ?? '';

export function GamesPage(_: { view: DspView }) {
  const { data, error, refresh } = useGamesLibrary();
  useRollover(refresh);
  const [open, setOpen] = useHashQuery(opened);
  // It loads beside the library, so the first game opened doesn't wait for it.
  useEffect(() => void loadPlaying().catch(() => undefined), []);
  const game = data?.games.find((each) => each.id === open);
  if (game)
    return (
      <Suspense fallback={<p role="status">Loading…</p>}>
        <Playing
          folder={folderOf(game)}
          key={game.id}
          game={game}
          introduced={refresh}
          close={() => {
            // Back to the library the game was opened from, or to it in the game's place.
            if ((history.state as { fromLibrary?: boolean } | null)?.fromLibrary) history.back();
            else {
              replaceHashQuery({});
              setOpen('');
            }
          }}
        />
      </Suspense>
    );
  return (
    <>
      <Header title="Daily" />
      <DataState data={data} error={error} retry={refresh}>
        {({ games }) => (
          <Library
            games={games}
            open={({ id }) => {
              pushHashQuery({ game: id }, { fromLibrary: true });
              setOpen(id);
            }}
          />
        )}
      </DataState>
    </>
  );
}
