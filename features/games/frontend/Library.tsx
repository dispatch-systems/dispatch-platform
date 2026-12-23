import type { CSSProperties } from 'react';
import { Check } from 'lucide-react';
import type { Game } from '../api/generated/Game.js';

/** Where a game's own files are. */
export const folderOf = (game: Game) => `./frames/${game.id.replaceAll('-', '_')}`;

// Each game's cover is the `cover.svg` in its folder.
const covers = import.meta.glob<string>('./frames/*/cover.svg', { eager: true, import: 'default' });
const coverOf = (game: Game) => covers[`${folderOf(game)}/cover.svg`];

/** Today's games, each in a ring that fills as the member's day in it goes on. */
function Daily({ games, open }: { games: Game[]; open: (game: Game) => void }) {
  return (
    <ul className="games-daily">
      {games.map((game) => {
        const done = game.progress === 100;
        return (
          <li key={game.id}>
            <button type="button" data-done={done} onClick={() => open(game)}>
              <span
                className="games-ring"
                style={{ '--played': `${game.progress}%` } as CSSProperties}
              >
                <img src={coverOf(game)} alt="" />
                {done && <Check size={16} strokeWidth={3} />}
              </span>
              <span>{game.name}</span>
              <small>{done ? 'Done' : game.progress ? 'Continue' : 'Play'}</small>
            </button>
          </li>
        );
      })}
    </ul>
  );
}

/** The games there are: the daily ones, then those played at any time once there is one. */
export function Library({ games, open }: { games: Game[]; open: (game: Game) => void }) {
  const others = games.filter((game) => game.progress === null);
  return (
    <>
      <Daily games={games.filter((game) => game.progress !== null)} open={open} />
      {others.length > 0 && (
        <section className="games-others">
          <h2>Games</h2>
          <ul className="games-library">
            {others.map((game) => (
              <li key={game.id}>
                <button type="button" className="games-card" onClick={() => open(game)}>
                  <img src={coverOf(game)} alt="" />
                  <span>{game.name}</span>
                </button>
              </li>
            ))}
          </ul>
        </section>
      )}
    </>
  );
}
