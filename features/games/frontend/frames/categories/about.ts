import type { About } from '../../game/about.js';
import { HowToPlay } from './HowToPlay.js';
import { share } from './share.js';
import { Statistics } from './Statistics.js';

export const about: About = { HowToPlay, Statistics, contrast: true, share };
