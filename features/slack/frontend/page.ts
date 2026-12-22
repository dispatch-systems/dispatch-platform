// Its workspaces' settings, its section of Settings, and its own sections of them, loaded when
// that page of Settings opens.
import './slack.css';
import './workspace/workspace.css';
import './integrations/integrations.css';
import './linked/linked.css';
export { CanvasSummary } from '../integrations/sync_canvases/frontend/CanvasSummary.js';
export { syncCanvasesWords } from '../integrations/sync_canvases/frontend/words.js';
export { SyncCanvasesSection } from '../integrations/sync_canvases/frontend/SyncCanvasesSection.js';
export { ChannelsSection } from './workspace/ChannelsSection.js';
export { IntegrationsSection } from './integrations/IntegrationsSection.js';
export { ImportFilesSection } from '../integrations/import_files/frontend/ImportFilesSection.js';
export { ImportSummary } from '../integrations/import_files/frontend/ImportSummary.js';
export { importFilesWords } from '../integrations/import_files/frontend/words.js';
export { Workspaces } from './workspace/Workspaces.js';
