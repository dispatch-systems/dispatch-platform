export type { AutomationsOverview } from './generated/AutomationsOverview';
export type { Automation } from './generated/Automation';
export type { Phone } from './generated/Phone';
export type { LastRun } from './generated/LastRun';
export type { RunStatus } from './generated/RunStatus';
export type { Template } from './generated/Template';
export type { Word } from './generated/Word';
export type { Preview } from './generated/Preview';
export type { PreviewPerson } from './generated/PreviewPerson';
export type { History } from './generated/History';
export type { Run } from './generated/Run';
export type { SentText } from './generated/SentText';
export type { TextOutcome } from './generated/TextOutcome';

/** What someone sets of an automation, as they make or change it. */
export interface AutomationInput {
  enabled: boolean;
  sendAt: string;
  backups: boolean;
  /** The connected phone it sends from, by its ID. */
  phone: string;
  message: string;
}
