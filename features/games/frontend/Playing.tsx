import { useCallback, useEffect, useRef, useState, type ComponentType } from 'react';
import { ChartNoAxesColumn, CircleHelp, Contrast, Trophy } from 'lucide-react';
import { ApiError } from '../../../core/shell/frontend/runtime/api.js';
import { useFillsWindow } from '../../../core/shell/frontend/runtime/fills.js';
import { Frame } from '../../../core/shell/frontend/runtime/Frame.js';
import { Modal } from '../../../core/shell/frontend/ui/index.js';
import { callGame, gameFrame, introduceGame } from '../api/client.js';
import type { Game } from '../api/generated/Game.js';
import { Heading } from './Heading.js';
import Share from './game/Share.js';
import { isGameCall, validateShare, type ValidatedShare } from './game/calls.js';
import { pacificDay } from './game/rollover.js';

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

/** A game, open: its page in a frame that fills the window, and its calls to its own routes. */
export default function Playing({
  folder,
  game,
  changed,
  close,
}: {
  game: Game;
  folder: string;
  /** Told when what the library says of the game has changed without it knowing. */
  changed: () => void;
  close: () => void;
}) {
  useFillsWindow();
  // How to play shows by itself the first time a member ever opens the game, on whichever
  // screen asks first, and from then on only when they ask for it.
  const HowToPlay = guides[`${folder}/HowToPlay.tsx`];
  // Whether it is showing, none until it first has in this visit.
  const [guided, setGuided] = useState<boolean>();
  const Leaderboard = leaderboards[`${folder}/Leaderboard.tsx`];
  const [revision, setRevision] = useState(0);
  const Statistics = statistics[`${folder}/Statistics.tsx`];
  const [panel, setPanel] = useState<'leaderboard' | 'statistics'>();
  const [menu, setMenu] = useState(false);
  const [puzzle, setPuzzle] = useState<number>();
  const [sharing, setSharing] = useState<ValidatedShare>();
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
        changed();
      },
      // Not kept: their next visit asks again.
      () => undefined,
    );
  }, [fresh, game.id, changed]);
  // Every game reads its day first. Asked for here, that doesn't wait for the game's own page,
  // which asks for itself if this one failed or the day has turned since.
  const early = useRef<{ day: string; board: Promise<unknown> }>(undefined);
  useEffect(() => {
    const asked = { day: pacificDay(), board: callGame(game.id, 'today') };
    early.current = asked;
    asked.board.catch(() => {
      if (early.current === asked) early.current = undefined;
    });
  }, [game.id]);
  // Whether a write ended with no answer to say it was kept: the next read of the board shows it.
  const unanswered = useRef(false);
  const heard = useCallback(
    (message: unknown, answer: (message: unknown) => void) => {
      if (message && typeof message === 'object') {
        if (
          'puzzle' in message &&
          typeof message.puzzle === 'number' &&
          Number.isSafeInteger(message.puzzle)
        ) {
          setPuzzle(message.puzzle);
          setSharing(undefined);
          notify.current = answer;
          answer(contrast);
          return;
        }
        if ('share' in message) {
          const result = validateShare(game.id, message.share);
          if (result) setSharing(result);
          return;
        }
      }
      if (message === 'leaderboard') {
        setPanel('leaderboard');
        return;
      }
      if (!isGameCall(message)) return;
      const { call } = message;
      const asked = early.current;
      early.current = undefined;
      const board = message.path === 'today' && asked?.day === pacificDay() && asked.board;
      // A board read may also confirm a write whose response was lost.
      (board || callGame(game.id, message.path, message.body)).then(
        (value) => {
          setRevision((before) => before + 1);
          if (unanswered.current && message.body === undefined) {
            unanswered.current = false;
            changed();
          }
          answer({ call, value });
        },
        (error: unknown) => {
          if (message.body !== undefined) unanswered.current = true;
          answer({ call, refused: error instanceof ApiError ? error.code : 'request_failed' });
        },
      );
    },
    [game.id, contrast, changed],
  );
  return (
    <>
      <Heading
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
        game={game.id}
        close={close}
        menuOpened={setMenu}
        contrast={
          (game.id === 'wordy' || game.id === 'categories') && (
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
              <span>High contrast</span>
            </button>
          )
        }
      >
        {Leaderboard && (
          <button type="button" onClick={() => setPanel('leaderboard')}>
            <Trophy size={16} />
            <span>Leaderboard</span>
          </button>
        )}
        {Statistics && (
          <button type="button" onClick={() => setPanel('statistics')}>
            <ChartNoAxesColumn size={18} />
            <span>Statistics</span>
          </button>
        )}
        {HowToPlay && (
          <button type="button" onClick={() => setGuided(true)}>
            <CircleHelp size={16} />
            <span>How to play</span>
          </button>
        )}
      </Heading>
      <Frame
        className="games-frame"
        path={gameFrame(game.id)}
        title={game.name}
        focused={!guided && !panel && !sharing && !menu}
        inert={menu}
        heard={heard}
      />
      {Statistics && panel === 'statistics' && (
        <Modal title="Statistics" onClose={() => setPanel(undefined)}>
          <Statistics revision={revision} />
        </Modal>
      )}
      {/* One at a time: how to play, come by itself behind the leaderboard, waits for it. */}
      {sharing && !panel && <Share result={sharing} close={() => setSharing(undefined)} />}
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
