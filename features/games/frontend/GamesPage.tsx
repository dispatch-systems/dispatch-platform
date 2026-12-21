import {
  lazy,
  Suspense,
  useCallback,
  useEffect,
  useRef,
  useState,
  type ComponentType,
} from 'react';
import { ArrowLeft, ChartNoAxesColumn, CircleHelp, Contrast, Trophy } from 'lucide-react';
import type { DspView } from '../../../core/accounts/api/index.js';
import { ApiError } from '../../../core/shell/frontend/runtime/api.js';
import { useFillsWindow } from '../../../core/shell/frontend/runtime/fills.js';
import {
  pushHashQuery,
  replaceHashQuery,
  useHashQuery,
} from '../../../core/shell/frontend/runtime/navigation.js';
import { Frame } from '../../../core/shell/frontend/runtime/Frame.js';
import { DataState, Header, Modal } from '../../../core/shell/frontend/ui/index.js';
import { callGame, gameFrame, introduceGame, useGamesLibrary } from '../api/client.js';
import type { Game } from '../api/generated/Game.js';
import { isGameCall, isPaletteScore, isCategoryScore, type GameShare } from './game/calls.js';
import './games.css';

// Card drawing and clipboard controls are only needed after a finished game.
const Share = lazy(() => import('./game/Share.js'));

// Each game's cover is the `cover.svg` in its folder.
const covers = import.meta.glob<string>('./frames/*/cover.svg', { eager: true, import: 'default' });
const folderOf = (game: Game) => `./frames/${game.id.replaceAll('-', '_')}`;
const coverOf = (game: Game) => covers[`${folderOf(game)}/cover.svg`];
// How a game is played is the `HowToPlay` its folder exports.
const guides = import.meta.glob<ComponentType<{ contrast: boolean; toggleContrast: () => void }>>(
  './frames/*/HowToPlay.tsx',
  {
    eager: true,
    import: 'HowToPlay',
  },
);
// A game's leaderboard is the `Leaderboard` its folder exports, when it has one.
const leaderboards = import.meta.glob<ComponentType<{ revision: number }>>(
  './frames/*/Leaderboard.tsx',
  {
    eager: true,
    import: 'Leaderboard',
  },
);

const statistics = import.meta.glob<ComponentType<{ revision: number }>>(
  './frames/*/Statistics.tsx',
  {
    eager: true,
    import: 'Statistics',
  },
);

/** The game the address names as open, `?game=<id>`. */
const opened = (query: URLSearchParams) => query.get('game') ?? '';

export function GamesPage(_: { view: DspView }) {
  const { data, error, refresh } = useGamesLibrary();
  const [open, setOpen] = useHashQuery(opened);
  const game = data?.games.find((each) => each.id === open);
  if (game)
    return (
      <Playing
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
function Playing({
  game,
  introduced,
  close,
}: {
  game: Game;
  /** Told once the member has been shown how to play, which the library then says. */
  introduced: () => void;
  close: () => void;
}) {
  useFillsWindow();
  // How to play shows by itself the first time a member ever opens the game, on whichever
  // screen asks first, and from then on only when they ask for it.
  const HowToPlay = guides[`${folderOf(game)}/HowToPlay.tsx`];
  // Whether it is showing, none until it first has in this visit.
  const [guided, setGuided] = useState<boolean>();
  const Leaderboard = leaderboards[`${folderOf(game)}/Leaderboard.tsx`];
  const [revision, setRevision] = useState(0);
  const Statistics = statistics[`${folderOf(game)}/Statistics.tsx`];
  const [panel, setPanel] = useState<'leaderboard' | 'statistics'>();
  const [puzzle, setPuzzle] = useState<number>();
  const [sharing, setSharing] = useState<GameShare>('');
  const [contrast, setContrast] = useState(() => {
    try {
      return localStorage.getItem(`games.${game.id}.contrast`) === 'true';
    } catch {
      return false;
    }
  });
  const notify = useRef<(value: boolean) => void>(undefined);
  const toggleContrast = () => {
    setContrast(!contrast);
    notify.current?.(!contrast);
    try {
      localStorage.setItem(`games.${game.id}.contrast`, String(!contrast));
    } catch {
      // This visit still uses the chosen colors.
    }
  };
  const fresh = !!HowToPlay && !game.introduced;
  useEffect(() => {
    if (!fresh) return;
    introduceGame(game.id).then(
      ({ first }) => {
        // Not over a game they have gone on with: they may have asked for it and read it
        // while this was on its way.
        if (first) setGuided((shown) => shown ?? true);
        introduced();
      },
      // Not kept: their next visit asks again.
      () => undefined,
    );
  }, [fresh, game.id, introduced]);
  const heard = useCallback(
    (message: unknown, answer: (message: unknown) => void) => {
      if (message && typeof message === 'object') {
        if (
          'puzzle' in message &&
          typeof message.puzzle === 'number' &&
          Number.isSafeInteger(message.puzzle)
        ) {
          setPuzzle(message.puzzle);
          setSharing('');
          notify.current = answer;
          answer(contrast);
          return;
        }
        if ('share' in message) {
          const value = message.share;
          if (game.id === 'categories' && isCategoryScore(value)) setSharing(value);
          if (game.id === 'huey' && isPaletteScore(value)) setSharing(value);
          if (game.id !== 'huey' && typeof value === 'string') setSharing(value);
          return;
        }
      }
      if (message === 'leaderboard') {
        setPanel('leaderboard');
        return;
      }
      if (!isGameCall(message)) return;
      const { call } = message;
      // A board read may also confirm a write whose response was lost.
      callGame(game.id, message.path, message.body).then(
        (value) => {
          setRevision((before) => before + 1);
          answer({ call, value });
        },
        (error: unknown) =>
          answer({ call, refused: error instanceof ApiError ? error.code : 'request_failed' }),
      );
    },
    [game.id, contrast],
  );
  return (
    <>
      <Header
        title={
          puzzle ? (
            <>
              {game.name}{' '}
              <small className="games-puzzle">
                #{game.id === 'vault' ? String(puzzle).padStart(3, '0') : puzzle}
              </small>
            </>
          ) : (
            game.name
          )
        }
      >
        <div className="games-actions" data-game={game.id}>
          {(game.id === 'wordy' || game.id === 'categories') && (
            <button
              type="button"
              aria-label="High contrast"
              title="High contrast"
              aria-pressed={contrast}
              // A mouse click should leave physical typing in the game frame.
              onMouseDown={(event) => event.preventDefault()}
              onClick={toggleContrast}
            >
              <Contrast size={17} />
            </button>
          )}
          {Leaderboard && (
            <button type="button" aria-label="Leaderboard" onClick={() => setPanel('leaderboard')}>
              <Trophy size={16} aria-hidden="true" />
              <span>Leaderboard</span>
            </button>
          )}
          {Statistics && (
            <button type="button" aria-label="Statistics" onClick={() => setPanel('statistics')}>
              <ChartNoAxesColumn size={18} />
              <span>Statistics</span>
            </button>
          )}
          {HowToPlay && (
            <button type="button" aria-label="How to play" onClick={() => setGuided(true)}>
              <CircleHelp size={16} aria-hidden="true" />
              <span>How to play</span>
            </button>
          )}
          <button type="button" aria-label="Games" onClick={close}>
            <ArrowLeft size={16} />
            {Statistics ? <span>Games</span> : 'Games'}
          </button>
        </div>
      </Header>
      <Frame
        className="games-frame"
        path={gameFrame(game.id)}
        title={game.name}
        focused={!guided && !panel && !sharing}
        heard={heard}
      />
      {Statistics && panel === 'statistics' && (
        <Modal title="Statistics" onClose={() => setPanel(undefined)}>
          <Statistics revision={revision} />
        </Modal>
      )}
      {/* One at a time: how to play, come by itself behind the leaderboard, waits for it. */}
      {sharing && !panel && (
        <Suspense
          fallback={
            <Modal title="Share result" onClose={() => setSharing('')}>
              <p role="status">Loading…</p>
            </Modal>
          }
        >
          <Share result={sharing} close={() => setSharing('')} />
        </Suspense>
      )}
      {HowToPlay && guided && !panel && !sharing && (
        <Modal title="How to play" onClose={() => setGuided(false)}>
          <HowToPlay contrast={contrast} toggleContrast={toggleContrast} />
        </Modal>
      )}
      {Leaderboard && panel === 'leaderboard' && (
        <Modal title="Leaderboard" onClose={() => setPanel(undefined)}>
          <Leaderboard revision={revision} />
        </Modal>
      )}
    </>
  );
}
