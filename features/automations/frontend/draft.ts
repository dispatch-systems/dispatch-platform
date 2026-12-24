import type {
  Automation,
  AutomationInput,
  AutomationsOverview,
  Options,
  Template,
} from '../api/index.js';
import { available } from './recipients.js';

// An automation as its editor writes it, and what is read off it.

export interface Draft {
  enabled: boolean;
  /** Whether only a person runs it. The time and the switch are kept, should it be scheduled again. */
  manual: boolean;
  /** HH:MM. */
  time: string;
  backups: boolean;
  message: string;
  options: Options;
}
/** The one way a step changes the draft. */
export type Change = (patch: Partial<Draft>) => void;

/** The draft an editor opens on: `automation` as saved, or a new one from `template`. */
export function openDraft(
  template: Template,
  automation: Automation | undefined,
  { phones, workspaces }: AutomationsOverview,
): Draft {
  const saved = automation?.options;
  const sendAt = automation?.sendAt ?? template.sendAt;
  return {
    enabled: automation?.enabled ?? false,
    manual: !sendAt,
    time: sendAt || template.sendAt,
    backups: automation?.backups ?? false,
    message: automation?.message ?? template.message,
    options: {
      weekday: saved?.weekday ?? template.weekday,
      names: saved?.names ?? false,
      daysOff: saved?.daysOff ?? false,
      overrides: saved?.overrides ?? [],
      delivery: {
        method: saved?.delivery.method ?? (phones.length ? 'sms' : 'slack'),
        team: saved?.delivery.team || (workspaces.length === 1 ? workspaces[0]?.id : '') || '',
        sender: saved?.delivery.sender || 'Scheduling',
        phone: automation?.phone ?? (phones.length === 1 ? phones[0]?.id : '') ?? '',
        number: '',
        account: '',
      },
    },
  };
}

/** What saving the draft sends. */
export const inputOf = ({
  enabled,
  manual,
  time,
  backups,
  message,
  options,
}: Draft): AutomationInput => ({
  enabled: !manual && enabled,
  sendAt: manual ? '' : time,
  backups,
  phone: options.delivery.phone,
  options,
  message: message.trim(),
});

/** Whether `draft` has edits to lose: what it would save, or its message as typed, isn't as opened. */
export const changed = (draft: Draft, opened: Draft) =>
  draft.message !== opened.message ||
  JSON.stringify(inputOf(draft)) !== JSON.stringify(inputOf(opened));

/** What the draft needs before it can be saved. One that is off may be saved with no sender yet. */
export function missing(
  { enabled, manual, message, options }: Draft,
  overview: AutomationsOverview,
) {
  const sends = enabled || manual;
  const fallsShort = !available(options.delivery, overview);
  const overridden = options.overrides.some((o) => !available(o.delivery, overview));
  return {
    message: !message.trim(),
    /** The step that chooses the sender missing. */
    sender: sends && fallsShort ? 'Delivery' : sends && overridden ? 'Drivers' : undefined,
  } as const;
}
