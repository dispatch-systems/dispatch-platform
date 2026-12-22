import { startGame } from '../../game/index.js';
import { SliceGame } from './SliceGame.js';
startGame((server) => <SliceGame server={server} />);
