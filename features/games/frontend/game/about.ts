import type { ComponentType } from 'react';

/** A result as the Games page shares it: in words, and on a card when its game draws one. */
export type Shared = {
  text: string;
  card?: { number: number; draw: (canvas: HTMLCanvasElement) => void };
};

/** What the Games page shows around a game, which the `about.ts` in its folder says. */
export type About = {
  /** How it is played, in a few lines. */
  HowToPlay?: ComponentType<{ contrast: boolean; toggleContrast: () => void }>;
  /** The member's own statistics. `revision` advances when the game receives a reply. */
  Statistics?: ComponentType<{ revision: number }>;
  /** Whether it has a high contrast, which `startGame` tells it of. */
  contrast?: boolean;
  /** How many digits its puzzle's number is written with, at the least. */
  digits?: number;
  /**
   * What it makes of the scores its page sent to share, none when they aren't its own. They are
   * all that may cross from its page, never an answer. Without it, its page sends text.
   */
  share?: (value: unknown) => Shared | undefined;
};

/** The result a game's page `sent` to share, as what the game says `about` itself makes it. */
export function sharedBy(about: About | undefined, sent: unknown): Shared | undefined {
  if (about?.share) return about.share(sent);
  return typeof sent === 'string' ? { text: sent } : undefined;
}
