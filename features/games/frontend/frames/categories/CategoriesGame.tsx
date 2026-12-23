import type { CSSProperties } from 'react';
import { CalendarCheck2, Check, CircleCheck, Shuffle, X } from 'lucide-react';
import type { GameServer } from '../../game/index.js';
import { DailyResult } from '../../game/DailyResult.js';
import { useCategories } from './useCategories.js';
import { symbols, tileText, tileWidth } from './board.js';
import type { CategoryScore } from './share.js';
import './categories.css';

export function CategoriesGame({ server, contrast }: { server: GameServer; contrast: boolean }) {
  const {
    board,
    grid,
    selected,
    order,
    toggle,
    shuffle,
    clear,
    submit,
    message,
    sending,
    failed,
    refresh,
  } = useCategories(server);
  const retry = failed && (
    <div role="alert">
      Couldn’t load Categories.{' '}
      <button type="button" className="text-button" onClick={refresh}>
        Retry
      </button>
    </div>
  );
  if (!board) return <main className="categories">{retry || <p role="status">Loading…</p>}</main>;
  const { number, groups, result, tiles, mistakes } = board;
  const solved = groups.filter((g) => g.solved).length;
  const lost = mistakes === 4;
  const visible = order.filter((i) => !groups.some((group) => group.tiles.includes(i)));
  return (
    <main className="categories" data-contrast={contrast}>
      <div className={result ? 'categories-finished' : 'categories-play'}>
        {result ? (
          <h2 role="status" data-lost={lost}>
            {lost ? (
              <>
                <CalendarCheck2 size={22} />
                {solved} of 4 solved
              </>
            ) : (
              <>
                <CircleCheck size={22} />
                {mistakes === 0
                  ? 'Perfect!'
                  : `Solved with ${mistakes} ${mistakes === 1 ? 'mistake' : 'mistakes'}`}
              </>
            )}
          </h2>
        ) : (
          <div className="categories-status">
            <div>
              <span className="categories-mark" aria-hidden="true">
                {symbols.map((s, i) => (
                  <i key={s} data-level={i} />
                ))}
              </span>
              <b>{solved} of 4</b> solved
            </div>
            <div>
              Mistakes left{' '}
              <span className="categories-dots" role="img" aria-label={String(4 - mistakes)}>
                {symbols.map((s, i) => (
                  <i key={s} data-used={i >= 4 - mistakes} />
                ))}
              </span>
            </div>
          </div>
        )}
        <div
          ref={grid}
          className="categories-board"
          role="group"
          aria-label="Puzzle"
          aria-busy={sending}
        >
          {groups.map((g) => (
            <div
              className="categories-group"
              key={g.level}
              data-level={g.level}
              data-missed={!g.solved}
            >
              {contrast && <strong>{symbols[g.level]}</strong>}
              <b>{g.title}</b>
              <span>{g.tiles.map((t) => tiles[t]).join(' · ')}</span>
              {result &&
                (g.solved ? (
                  <Check size={15} aria-label="Solved" />
                ) : (
                  <X size={15} aria-label="Missed" />
                ))}
            </div>
          ))}
          {visible.map((i) => {
            const picked = selected.includes(i);
            return (
              <button
                type="button"
                key={i}
                className="categories-tile"
                data-tile={i}
                style={{ '--wide': tileWidth(tiles[i]!) } as CSSProperties}
                aria-pressed={picked}
                data-miss={picked && (message === 'One away!' || message === 'Try again')}
                aria-disabled={sending}
                onClick={() => toggle(i)}
              >
                {tileText(tiles[i]!)}
                {picked && <Check size={14} aria-hidden="true" />}
              </button>
            );
          })}
        </div>
        {result ? (
          <DailyResult
            game="Categories"
            resetsAt={board.resetsAt}
            score={result}
            server={server}
            retry={failed ? refresh : undefined}
            share={
              {
                number,
                points: result.points,
                streak: result.streak,
                history: result.history,
                solved,
                contrast,
              } satisfies CategoryScore
            }
          />
        ) : (
          <>
            <div className="categories-feedback" role="status">
              {retry || message}
            </div>
            <div className="categories-actions">
              <button type="button" onClick={shuffle} disabled={sending}>
                <Shuffle size={16} />
                Shuffle
              </button>
              <button type="button" onClick={clear} disabled={sending || !selected.length}>
                Deselect all
              </button>
              <button
                type="button"
                className="primary"
                onClick={submit}
                disabled={sending || failed || selected.length !== 4}
              >
                Submit
              </button>
            </div>
          </>
        )}
      </div>
    </main>
  );
}
