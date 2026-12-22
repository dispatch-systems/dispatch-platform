import { startGame } from '../../game/index.js';
import { VaultGame } from './VaultGame.js';
startGame((server) => <VaultGame server={server} />);
