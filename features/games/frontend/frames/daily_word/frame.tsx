import { startGame } from '../../game/index.js';
import { DailyWordGame } from './DailyWordGame.js';

startGame((server) => <DailyWordGame server={server} />);
