import { lazy, Suspense, useCallback, useEffect, useState, type ComponentType } from 'react';
import { ArrowLeft } from 'lucide-react';
import type { DspView } from '../../../core/accounts/api/index.js';
import { ApiError } from '../../../core/shell/frontend/runtime/api.js';
import { useFillsWindow } from '../../../core/shell/frontend/runtime/fills.js';
import {
  pushHashQuery,
  replaceHashQuery,
  useHashQuery,
} from '../../../core/shell/frontend/runtime/navigation.js';
import { Frame } from '../../../core/shell/frontend/runtime/Frame.js';
import { usePreference } from '../../../core/shell/frontend/runtime/preferences.js';
import { DataState, Header, Modal } from '../../../core/shell/frontend/ui/index.js';
import { callGame, gameFrame, useGamesLibrary } from '../api/client.js';
import type { Game } from '../api/generated/Game.js';
import { isGameCall, type GameAnswer } from './game/calls.js';
import './games.css';

// Each game's cover is the `cover.svg` in its folder.
const covers = import.meta.glob<string>('./frames/*/cover.svg', { eager: true, import: 'default' });
const folderOf = (game: Game) => `./frames/${game.id.replaceAll('-', '_')}`;
const coverOf = (game: Game) => covers[`${folderOf(game)}/cover.svg`];
// How a game is played is the `HowToPlay` its folder exports, loaded when it is first shown.
const guides = Object.fromEntries(
  Object.entries(
    import.meta.glob<ComponentType>('./frames/*/HowToPlay.tsx', { import: 'HowToPlay' }),
  ).map(([path, load]) => [path, lazy(() => load().then((guide) => ({ default: guide })))]),
);

/** The game the address names as open, `?game=<id>`. */
const opened = (query: URLSearchParams) => query.get('game') ?? '';

export function GamesPage({ view }: { view: DspView }) {
  const { data, error, refresh } = useGamesLibrary();
  const [open, setOpen] = useHashQuery(opened);
  const game = data?.games.find((each) => each.id === open);
  if (game)
    return (
      <Playing
        view={view}
        game={game}
        close={() => {
          // Back to the library the game was opened from, or to it in the game's place.
          if ((history.state as { fromLibrary?: boolean } | null)?.fromLibrary) history.back();
          else {
            replaceHashQuery({});
            setOpen('');
          }
        }}
      />
    );
  return (
    <>
      <Header title="Games" />
      <DataState data={data} error={error} retry={refresh}>
        {(library) => (
          <ul className="games-library">
            {library.games.map((each) => (
              <li key={each.id}>
                <button
                  type="button"
                  className="games-card"
                  onClick={() => {
                    pushHashQuery({ game: each.id }, { fromLibrary: true });
                    setOpen(each.id);
                  }}
                >
                  {coverOf(each) && <img src={coverOf(each)} alt="" />}
                  <span>{each.name}</span>
                </button>
              </li>
            ))}
          </ul>
        )}
      </DataState>
    </>
  );
}

/** A game, open: its page in a frame that fills the window, and its calls to its own routes. */
function Playing({ view, game, close }: { view: DspView; game: Game; close: () => void }) {
  useFillsWindow();
  // How to play shows by itself the first time a member ever opens the game, and from then
  // on only when they ask for it.
  const HowToPlay = guides[`${folderOf(game)}/HowToPlay.tsx`];
  const { value: introduced, change } = usePreference(view, 'games.introduced');
  const first = !!HowToPlay && !introduced?.games.includes(game.id);
  const [guided, setGuided] = useState(first);
  useEffect(() => {
    if (first) change((now) => ({ games: [...(now?.games ?? []), game.id] }));
    // eslint-disable-next-line react-hooks/exhaustive-deps -- `change` is made anew each render; the first showing is what keeps it, once
  }, [first, game.id]);
  const heard = useCallback(
    (message: unknown, answer: (message: GameAnswer) => void) => {
      if (!isGameCall(message)) return;
      const { call } = message;
      callGame(game.id, message.path, message.body).then(
        (value) => answer({ call, value }),
        (error: unknown) =>
          answer({ call, refused: error instanceof ApiError ? error.code : 'request_failed' }),
      );
    },
    [game.id],
  );
  return (
    <>
      <Header title={game.name}>
        <div className="games-actions">
          {HowToPlay && (
            <button type="button" onClick={() => setGuided(true)}>
              How to play
            </button>
          )}
          <button type="button" onClick={close}>
            <ArrowLeft size={16} />
            Games
          </button>
        </div>
      </Header>
      <Frame
        key={game.id}
        className="games-frame"
        path={gameFrame(game.id)}
        title={game.name}
        focused={!guided}
        heard={heard}
      />
      {HowToPlay && guided && (
        <Modal title="How to play" onClose={() => setGuided(false)}>
          <Suspense>
            <HowToPlay />
          </Suspense>
        </Modal>
      )}
    </>
  );
}
