import { useCallback } from 'react';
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
import { DataState, Header } from '../../../core/shell/frontend/ui/index.js';
import { callGame, gameFrame, useGamesLibrary } from '../api/client.js';
import type { Game } from '../api/generated/Game.js';
import { isGameCall, type GameAnswer } from './game/calls.js';
import './games.css';

// Each game's cover is the `cover.svg` in its folder.
const covers = import.meta.glob<string>('./frames/*/cover.svg', { eager: true, import: 'default' });
const coverOf = (game: Game) => covers[`./frames/${game.id.replaceAll('-', '_')}/cover.svg`];

/** The game the address names as open, `?game=<id>`. */
const opened = (query: URLSearchParams) => query.get('game') ?? '';

export function GamesPage(_: { view: DspView }) {
  const { data, error, refresh } = useGamesLibrary();
  const [open, setOpen] = useHashQuery(opened);
  const game = data?.games.find((each) => each.id === open);
  if (game)
    return (
      <Playing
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
function Playing({ game, close }: { game: Game; close: () => void }) {
  useFillsWindow();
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
        <button type="button" onClick={close}>
          <ArrowLeft size={16} />
          Games
        </button>
      </Header>
      <Frame
        key={game.id}
        className="games-frame"
        path={gameFrame(game.id)}
        title={game.name}
        focused
        heard={heard}
      />
    </>
  );
}
