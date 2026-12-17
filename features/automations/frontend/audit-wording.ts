import type { AuditPhrases, AuditWording } from '../../../core/shell/frontend/runtime/slots.js';

// How Automations's events read in the activity log: each change to an automation, and each
// day's run of one, sent or not.

const phrases: AuditPhrases = {
  'automations.added': (e, { strong }) => ['added the automation ', strong(e.detail)],
  'automations.changed': (e, { strong }) => ['changed the automation ', strong(e.detail)],
  'automations.turned_on': (e, { strong }) => ['turned on the automation ', strong(e.detail)],
  'automations.turned_off': (e, { strong }) => ['turned off the automation ', strong(e.detail)],
  'automations.deleted': (e, { strong }) => ['deleted the automation ', strong(e.detail)],
  'automations.test_sent': (e, { strong }) => ['sent a test of the automation ', strong(e.detail)],
  'automations.run_sent': (e, { strong }) => ['sent the automation ', strong(e.detail)],
  'automations.run_skipped': (e, { strong }) => ['did not send the automation ', strong(e.detail)],
};

export const wording: AuditWording = {
  phrases,
  spoken: Object.keys(phrases),
  fields: { reason: 'Reason', to: 'To', from: 'From', channel: 'Channel' },
};
