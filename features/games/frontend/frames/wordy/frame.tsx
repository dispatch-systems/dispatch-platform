import { startGame } from '../../game/index.js';
import { WordyGame } from './WordyGame.js';

startGame((server) => <WordyGame server={server} />);
