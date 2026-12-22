import { startGame } from '../../game/index.js';
import { CategoriesGame } from './CategoriesGame.js';
startGame((server, contrast) => <CategoriesGame server={server} contrast={contrast} />);
