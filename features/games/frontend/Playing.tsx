import { useCallback, useEffect, useRef, useState } from 'react';
import { ChartNoAxesColumn, CircleHelp, Contrast, Trophy } from 'lucide-react';
import { ApiError } from '../../../core/shell/frontend/runtime/api.js';
import { useFillsWindow } from '../../../core/shell/frontend/runtime/fills.js';
import { Frame } from '../../../core/shell/frontend/runtime/Frame.js';
import { Modal } from '../../../core/shell/frontend/ui/index.js';
import { callGame, gameFrame, introduceGame } from '../api/client.js';
import type { Game } from '../api/generated/Game.js';
import { Heading } from './Heading.js';
import type { About, Shared } from './game/about.js';
import { isGameCall } from './game/calls.js';
import { DailyLeaderboard } from './game/Leaderboard.js';
import { pacificDay } from './game/rollover.js';
import Share from './game/Share.js';

const abouts = import.meta.glob<About>('./frames/*/about.ts', { eager: true, import: 'about' });

/** What the game in `folder` makes of the result its page sent to share. */
function sharedOf(folder: string, sent: unknown): Shared | undefined {
  const share = abouts[`${folder}/about.ts`]?.share;
  if (share) return share(sent);
  return typeof sent === 'string' ? { text: sent } : undefined;
}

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
  const about = abouts[`${folder}/about.ts`];
  const HowToPlay = about?.HowToPlay;
  const Statistics = about?.Statistics;
  const daily = game.progress !== null;
  // How to play shows by itself the first time a member ever opens the game, on whichever
  // screen asks first, and from then on only when they ask for it. None until it first has in
  // this visit.
  const [guided, setGuided] = useState<boolean>();
  const [revision, setRevision] = useState(0);
  const [panel, setPanel] = useState<'leaderboard' | 'statistics'>();
  const [menu, setMenu] = useState(false);
  const [puzzle, setPuzzle] = useState<number>();
  const [sharing, setSharing] = useState<Shared>();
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
  // A daily game reads its day first. Asked for here, that doesn't wait for the game's own page,
  // which asks for itself if this one failed or the day has turned since.
  const early = useRef<{ day: string; board: Promise<unknown> }>(undefined);
  useEffect(() => {
    if (!daily) return;
    const asked = { day: pacificDay(), board: callGame(game.id, 'today') };
    early.current = asked;
    asked.board.catch(() => {
      if (early.current === asked) early.current = undefined;
    });
  }, [daily, game.id]);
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
          const result = sharedOf(folder, message.share);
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
    [game.id, folder, contrast, changed],
  );
  return (
    <>
      <Heading
        title={
          puzzle ? (
            <>
              {game.name}{' '}
              <small className="games-puzzle">
                #{String(puzzle).padStart(about?.digits ?? 0, '0')}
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
          about?.contrast && (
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
        {daily && (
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
      {sharing && !panel && (
        <Share game={game.name} result={sharing} close={() => setSharing(undefined)} />
      )}
      {HowToPlay && guided && !panel && !sharing && (
        <Modal title="How to play" onClose={() => setGuided(false)}>
          <HowToPlay contrast={contrast} toggleContrast={toggleContrast} />
        </Modal>
      )}
      {daily && panel === 'leaderboard' && (
        <Modal title="Leaderboard" onClose={() => setPanel(undefined)}>
          <DailyLeaderboard game={game.id} revision={revision} />
        </Modal>
      )}
    </>
  );
}
