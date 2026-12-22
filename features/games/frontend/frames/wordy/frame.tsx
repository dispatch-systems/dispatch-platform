import { startGame } from '../../game/index.js';
import { WordyGame } from './WordyGame.js';

startGame((server, contrast) => <WordyGame server={server} contrast={contrast} />);
