import { startGame } from '../../game/index.js';
import { PinCityGame } from './PinCityGame.js';
startGame((server) => <PinCityGame server={server} />);
