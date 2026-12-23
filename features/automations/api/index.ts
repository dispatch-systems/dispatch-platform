import type { Options } from './generated/Options';
export type { Options };
export type { Destination } from './generated/Destination';
export type { Workspace } from './generated/Workspace';
export type { Contact } from './generated/Contact';
export type { Method } from './generated/Method';
export type { Override } from './generated/Override';
export type { AutomationsOverview } from './generated/AutomationsOverview';
export type { Automation } from './generated/Automation';
export type { Phone } from './generated/Phone';
export type { LastRun } from './generated/LastRun';
export type { RunStatus } from './generated/RunStatus';
export type { Template } from './generated/Template';
export type { Covers } from './generated/Covers';
export type { Word } from './generated/Word';
export type { Preview } from './generated/Preview';
export type { PreviewPerson } from './generated/PreviewPerson';
export type { History } from './generated/History';
export type { RunReview } from './generated/RunReview';
export type { RunRecipient } from './generated/RunRecipient';
export type { Run } from './generated/Run';
export type { RunDetails } from './generated/RunDetails';
export type { SentText } from './generated/SentText';
export type { Channel } from './generated/Channel';
export type { TextOutcome } from './generated/TextOutcome';

/** What someone sets of an automation, as they make or change it. */
export interface AutomationInput {
  options: Options;
  enabled: boolean;
  sendAt: string;
  backups: boolean;
  /** The connected phone it sends from, by its ID. */
  phone: string;
  message: string;
}
