import type { CSSProperties } from 'react';
import { Check, Gamepad2 } from 'lucide-react';
import { dspHash } from '../../../../core/shell/frontend/runtime/navigation.js';
import type { WidgetProps } from '../../../../core/shell/frontend/runtime/slots.js';
import {
  WidgetCount,
  WidgetFooter,
  WidgetLink,
  widgetFit,
} from '../../../../core/shell/frontend/ui/Widget.js';
import { useHubToday } from '../../api/client.js';
import type { HubGame } from '../../api/generated/HubGame.js';
import { across, place } from './today.js';
import './today.css';

/**
 * The member's day at the games hub, and how their DSP does today, at any size from one cell to
 * four by four: each daily game in a ring that fills as it is played, as large as they all fit,
 * or in a single cell how many are done; and from two rows and columns the DSP's place. It opens
 * the Games page. Without an answer of the hub's it is its header alone.
 */
export function TodayWidget({ columns, rows, view }: WidgetProps) {
  const { data } = useHubToday();
  const { narrow, tall } = widgetFit({ columns, rows });
  const games = data?.games ?? [];
  const wide = across(games.length, columns, rows);
  return (
    <WidgetLink
      className="games-today"
      href={dspHash(view.dsp.id, 'games')}
      columns={columns}
      rows={rows}
      icon={Gamepad2}
      label="Games"
      short="Play"
    >
      {!games.length ? null : narrow && !tall ? (
        <WidgetCount
          count={games.filter((game) => game.progress === 100).length}
          label={`of ${games.length} done`}
        />
      ) : (
        <div
          className="games-today-rings"
          style={{ '--across': wide, '--down': Math.ceil(games.length / wide) } as CSSProperties}
        >
          {games.map((game) => (
            <Ring key={game.id} game={game} />
          ))}
        </div>
      )}
      {!narrow && tall && data?.rank && (
        <WidgetFooter>
          <span>{view.dsp.code?.toUpperCase() ?? view.dsp.name} today</span>
          <strong>
            {place(data.rank)} of {data.of}
          </strong>
        </WidgetFooter>
      )}
    </WidgetLink>
  );
}

const Ring = ({ game }: { game: HubGame }) => (
  <span
    className="games-today-ring"
    data-done={game.progress === 100}
    style={{ '--played': `${game.progress}%` } as CSSProperties}
  >
    <img src={game.cover} alt={game.name} style={{ background: game.color }} />
    {game.progress === 100 && <Check strokeWidth={3.4} aria-hidden="true" />}
  </span>
);
