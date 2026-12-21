import type { ReactNode } from 'react';
import { createRoot } from 'react-dom/client';
import { performancePolicy } from '../../../../core/shell/frontend/lib/performance-policy.js';
import { frameHost } from '../../../../core/shell/frontend/runtime/frames.js';
import type { GameAnswer, GameCall } from './calls.js';
import './game.css';

// What every game starts from. A game is a folder in `frames/` whose `frame.tsx` calls
// `startGame` with what it draws: it gets the dashboard's look and theme, and `server`, its
// own routes on the server.

/** A game's own routes, `/api/dsp/games/<the game>/<path>`, called for it by the Games page. */
export type GameServer = {
  statistics(): void;
  leaderboard(): void;
  puzzle(number: number): void;
  share(text: string): void;
  read<T>(path: string): Promise<T>;
  send<T>(path: string, body: unknown): Promise<T>;
};

/** A call its route refused, with the route's code for why. */
export class GameRefused extends Error {
  constructor(readonly code: string) {
    super(code);
  }
}

/** Draws the game, giving it its routes on the server. */
export function startGame(draw: (server: GameServer, contrast: boolean) => ReactNode) {
  const waiting = new Map<number, (answer: GameAnswer) => void>();
  const root = createRoot(document.getElementById('root')!);
  const say = frameHost((message) => {
    if (typeof message === 'boolean') {
      root.render(draw(server, message));
      return;
    }
    const answer = message as GameAnswer;
    waiting.get(answer.call)?.(answer);
    waiting.delete(answer.call);
  });
  let calls = 0;
  const call = <T>(asked: Omit<GameCall, 'call'>) =>
    new Promise<T>((resolve, reject) => {
      const id = ++calls;
      // The host bounds the network request. Also release the frame if the message
      // itself never arrives. A late answer no longer has a waiting caller.
      const timer = setTimeout(() => {
        waiting.delete(id);
        reject(new GameRefused('request_timeout'));
      }, 2 * performancePolicy.readTimeoutMs);
      waiting.set(id, (answer) => {
        clearTimeout(timer);
        if ('refused' in answer) reject(new GameRefused(answer.refused));
        else resolve(answer.value as T);
      });
      say({ ...asked, call: id } satisfies GameCall);
    });
  const server: GameServer = {
    leaderboard: () => say('leaderboard'),
    statistics: () => say('statistics'),
    puzzle: (puzzle) => say({ puzzle }),
    share: (share) => say({ share }),
    read: (path) => call({ path }),
    send: (path, body) => call({ path, body }),
  };
  root.render(draw(server, false));
}
