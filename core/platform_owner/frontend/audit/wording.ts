import type { AuditChange, AuditEvent } from '../../api/index.js';
import { errorLabel } from '../../../shell/frontend/runtime/api.js';
import {
  calendarDay,
  calendarMonthDay,
  elapsed,
  timeOfDay,
  title,
} from '../../../shell/frontend/lib/format.js';
import { featureCatalog } from '../../../shell/frontend/runtime/features.js';
import {
  platformFeatureLabel as featureLabel,
  platformPermissionLabel,
} from '../../../shell/frontend/runtime/slots.js';
import { collections } from '../../../collection/api/generated/collections.js';
import type { BackupRuleInput } from '../../../backups/api/index.js';
import { keepText, ruleText } from '../dsps/backupRules.js';
import { statusLabels as demoStatusLabels } from '../clients/statuses.js';
import type {
  AuditPart,
  AuditPhrases,
  AuditWording,
  AuditWords,
} from '../../../shell/frontend/runtime/slots.js';

// Where a request for a demo stands, as New Clients names each status.
const demoStatus: Record<string, string> = demoStatusLabels;

export const views = new Set([
  'dsp.view_opened',
  'dsp.owner_view_opened',
  'dsp.linked_view_opened',
]);

// Each owner words its own events through the audit wording slot; the log's loader hands
// their wording over before the log opens. The wording here is the platform's own.
let owners: readonly AuditWording[] = [];
export function installWording(wording: readonly AuditWording[]) {
  owners = wording;
}

// A sentence is built from parts so the feed and the export share one wording.
type Part = AuditPart;
const strong = (value: string): Part => ({ strong: value });
const dsp = (e: AuditEvent) => strong(e.dspName ?? 'a DSP');
const day = (value: string) =>
  /^\d{4}-\d{2}-\d{2}$/.test(value) ? calendarMonthDay(value) : value;
// Earlier schedule events stored the schedule's id where its name belongs.
const named = (kind: string, name: string | null | undefined): Part[] =>
  name && !/^schedule_[0-9a-f]+$/.test(name) ? [`the ${kind} `, strong(name)] : [`a ${kind}`];
/** A connection by its catalog name. */
const connectionName = (id: string) =>
  featureCatalog.find((entry) => entry.kind === 'connection' && entry.id === id)?.label;

const phrases: AuditPhrases = {
  'member.invited': (e) => ['invited ', strong(e.target ?? 'a new member')],
  'member.joined': () => ['joined the team'],
  'member.role_changed': (e) =>
    e.target ? ['changed ', strong(e.target), '’s role'] : ['changed a member’s role'],
  'member.removed': (e) =>
    e.target ? ['removed ', strong(e.target), ' from the team'] : ['removed a member'],
  'role.created': (e) => ['created ', ...named('role', e.detail)],
  'role.updated': (e) => ['updated ', ...named('role', e.target ?? e.detail)],
  'role.deleted': (e) => ['deleted ', ...named('role', e.detail)],
  'collection.cancelled': (e) => {
    if (e.target) return ['cancelled scheduled collection ', strong(e.target)];
    const name = collected(e);
    const date = fact(e, 'date');
    const through = fact(e, 'through');
    return [
      'cancelled ',
      ...(name ? ['the ', strong(`${name} collection`)] : ['a collection']),
      ...(date ? [' for ', strong(day(date))] : []),
      ...(date && through ? [' to ', strong(day(through))] : []),
    ];
  },
  'collection.started': (e) => ['started collecting ', strong(e.detail)],
  'schedule.created': (e) => ['created ', ...named('schedule', e.detail)],
  'schedule.updated': (e) => ['updated ', ...named('schedule', e.target ?? e.detail)],
  'schedule.toggled': (e) => {
    const enabled = e.changes.find((change) => change.field === 'enabled')?.to;
    const verb =
      enabled === 'true' ? 'turned on ' : enabled === 'false' ? 'turned off ' : 'toggled ';
    return [verb, ...named('schedule', e.detail)];
  },
  'schedule.deleted': (e) => ['deleted ', ...named('schedule', e.detail)],
  'connection.credentials_saved': (e) => [
    'saved ',
    strong(connectionName(e.detail) ?? title(e.detail || 'connection')),
    ' credentials',
  ],
  'connection.disabled': (e) => [
    'disconnected ',
    strong(connectionName(e.detail) ?? title(e.detail || 'a connection')),
    ...(fact(e, 'login') === 'deleted' ? [' and deleted its saved login'] : []),
  ],
  'connection.verification_submitted': (e) => [
    'submitted verification for ',
    strong(connectionName(e.detail) ?? title(e.detail || 'a connection')),
  ],
  'dsp.view_opened': () => ['opened this DSP'],
  'dsp.linked_view_opened': (e) => [
    'opened ',
    dsp(e),
    ...(e.detail ? [' as ', strong(e.detail)] : []),
  ],
  'dsp.owner_view_opened': (e) => [
    'opened ',
    dsp(e),
    ...(e.detail ? [' as ', strong(e.detail)] : []),
  ],
  'dsp.support_visibility_changed': (e) => [
    e.detail === 'shown' ? 'showed Platform support to ' : 'hid Platform support from ',
    dsp(e),
  ],
  'dsp.feature_enabled': (e) => ['enabled ', strong(featureLabel(e.detail)), ' for ', dsp(e)],
  'dsp.feature_disabled': (e) => ['disabled ', strong(featureLabel(e.detail)), ' for ', dsp(e)],
  'dsp.feature_hidden': (e) => ['hid ', strong(featureLabel(e.detail)), ' from ', dsp(e)],
  'dsp.feature_shown': (e) => ['showed ', strong(featureLabel(e.detail)), ' to ', dsp(e)],
  'dsp.feature_beta': (e) => ['put ', strong(featureLabel(e.detail)), ' in beta at ', dsp(e)],
  'dsp.beta_tester_added': (e) => [
    'added ',
    strong(e.target ?? 'a member'),
    ' as a beta tester at ',
    dsp(e),
  ],
  'dsp.beta_tester_removed': (e) => [
    'removed ',
    strong(e.target ?? 'a member'),
    ' as a beta tester at ',
    dsp(e),
  ],
  'dsp.backup_schedule_changed': (e) => [
    e.detail === 'on'
      ? 'turned on backups for '
      : e.detail === 'off'
        ? 'turned off backups for '
        : 'changed the backup schedule of ',
    dsp(e),
  ],
  'dsp.backup_requested': (e) => ['backed up ', dsp(e)],
  'dsp.backup_downloaded': (e) => ['downloaded a backup of ', dsp(e)],
  'dsp.ai_support_hidden': (e) => ['hid AI Support from ', dsp(e)],
  'dsp.ai_support_shown': (e) => ['showed AI Support to ', dsp(e)],
  'support.change_approved': (e) => [
    'approved the change for AI Support ticket ',
    strong(e.target ?? 'a ticket'),
  ],
  'support.change_declined': (e) => [
    'declined the change for AI Support ticket ',
    strong(e.target ?? 'a ticket'),
  ],
  'support.resumed': (e) => ['resumed AI Support ticket ', strong(e.target ?? 'a ticket')],
  'support.reopened': (e) => ['reopened AI Support ticket ', strong(e.target ?? 'a ticket')],
  'support.browser_opened': (e) => [
    'let AI Support see Dispatch as ',
    strong(e.detail),
    ' for ',
    strong(e.target ?? 'a ticket'),
  ],
  'dsp.code_changed': (e) => ['gave ', dsp(e), ' the short code ', strong(e.detail.toUpperCase())],
  'dsp.custom_id_changed': (e) => ['gave ', dsp(e), ' the custom ID ', strong(e.detail)],
  'dsp.settings_updated': () => ['updated DSP settings'],
  // A section of a DSP's Settings, by its label; its changes say what each field became.
  'settings.changed': (e) => ['changed ', strong(e.target ?? (e.detail || 'settings'))],
  'dsp.profile_completed': () => ['completed the DSP profile'],
  'demo_request.deleted': (e) => ['deleted the demo request from ', strong(e.target ?? 'a DSP')],
  'demo_request.replied': (e) => ['replied to the demo request from ', strong(e.target ?? 'a DSP')],
  'demo_request.status_changed': (e) => [
    'marked the demo request from ',
    strong(e.target ?? 'a DSP'),
    ' as ',
    strong(demoStatus[e.detail] ?? e.detail),
  ],
  'mail.retried': (e) => ['retried an email', ...(e.target ? [' to ', strong(e.target)] : [])],
  'mail.discarded': (e) => ['discarded an email', ...(e.target ? [' to ', strong(e.target)] : [])],
  'dsp.created': (e) => ['created ', dsp(e)],
  'dsp.setup_retried': (e) => [
    'retried setting up ',
    dsp(e),
    ...(e.changes.some((change) => change.field === 'error') ? [', which failed again'] : []),
  ],
  'dsp.removed': (e) => ['removed ', dsp(e)],
  'dsp.restored': (e) => ['restored ', dsp(e)],
  'dsp.suspended': (e) => ['disabled ', dsp(e)],
  'dsp.resumed': (e) => ['enabled ', dsp(e)],
  'dsp.deleted': (e) => ['deleted ', strong(e.detail || 'a DSP')],
  'audit.exported': () => ['exported the audit log'],
  'account.signed_in': () => ['signed in'],
  'account.linked': (e) => ['linked their account to ', strong(e.target ?? 'a member')],
  'account.unlinked': (e) => ['unlinked their account from ', strong(e.target ?? 'a member')],
  'account.sign_in_failed': () => ['entered a wrong password'],
  'account.locked_out': () => ['was locked out after too many sign-in attempts'],
  'account.second_factor_locked': () => [
    'was locked until a password reset, after too many wrong codes',
  ],
  'account.password_reset_requested': () => ['asked for a password reset link'],
  'account.password_changed': () => ['changed their password'],
  'account.password_reset': () => ['reset their password'],
  'account.passkey_added': () => ['added a passkey'],
  'account.passkey_removed': () => ['removed a passkey'],
  'account.authenticator_added': () => ['added an authenticator app'],
  'account.authenticator_removed': () => ['removed an authenticator app'],
  'account.second_factor_verified': (e) => [
    e.detail === 'authenticator'
      ? 'verified their identity with an authenticator app'
      : 'verified their identity with a passkey',
  ],
  'account.second_factor_failed': (e) => [
    e.detail === 'authenticator'
      ? 'entered a wrong authenticator code'
      : e.detail === 'passkey'
        ? 'was refused with a passkey'
        : 'entered a wrong recovery code',
  ],
  'account.recovery_codes_created': () => ['created new recovery codes'],
  'account.recovery_code_used': () => ['used a recovery code'],
  'account.session_revoked': () => ['signed out a session'],
  'account.other_sessions_revoked': () => ['signed out their other sessions'],
  'account.all_sessions_revoked': () => ['signed out all their sessions'],
  'diagnostics.fixtures_loaded': () => ['loaded demo data'],
  'development.fixtures_loaded': () => ['loaded demo data'],
};
// Outcomes describe the work itself; whoever asked for it moves to the second line.
const outcomes: Record<string, string> = {
  'collection.completed': 'completed',
  'collection.failed': 'failed',
  'collection.retrying': 'failed',
};
// Outcomes and joins carry facts rather than edits; their sentences spell them out.
const facts = new Set([
  'provider',
  'collection',
  'date',
  'through',
  'duration',
  'attempt',
  'invitedBy',
  'linked',
  'separated',
  'automatic',
  'reason',
  'openUntil',
  'login',
  'error',
  'verified',
  'ticket',
]);
const fact = (event: AuditEvent, field: string) =>
  event.changes.find((change) => change.field === field)?.to ?? '';
// A collection's outcome is named by its collection; one written before events named it, by
// its provider, as the provider words it.
const collected = (event: AuditEvent) => {
  const collection = collections.find((each) => each.kind === fact(event, 'collection'));
  if (collection) return collection.label;
  const provider = fact(event, 'provider');
  return owners.find((owner) => owner.collected?.[provider])?.collected?.[provider];
};
function outcome(event: AuditEvent): Part[] {
  const attempt = event.action === 'collection.retrying' && fact(event, 'attempt');
  const result = attempt
    ? ` attempt ${attempt} ${outcomes[event.action]}`
    : ` ${outcomes[event.action]}`;
  if (event.target) return ['Scheduled collection ', strong(event.target), result];
  const name = collected(event);
  const date = fact(event, 'date');
  const through = fact(event, 'through');
  return [
    name ? `${name} collection` : 'Collection',
    ...(date ? [' for ', strong(day(date))] : []),
    ...(date && through ? [' to ', strong(day(through))] : []),
    result,
  ];
}
const failures: Record<string, (provider: string) => string> = {
  manual_verification_required: (p) => `${p} needs verification — sign-in was challenged`,
  verification_expired: () => 'Verification expired before it was completed',
  provider_timeout: (p) => `${p} took too long to respond`,
  connection_required: (p) => `${p} is not connected`,
  roster_not_complete: () => 'The roster was not complete yet',
  job_cancelled: () => 'The collection was cancelled',
  browser_unavailable: () => 'The collection browser was unavailable',
  browser_start_failed: () => 'The collection browser could not start',
  browser_lost: () => 'The collection browser stopped responding',
  browser_closed: () => 'The collection browser stopped responding',
  browser_command_timeout: () => 'The collection browser stopped responding',
};
// These sentences already say what `detail` holds.
const spoken = new Set([
  'demo_request.status_changed',
  'role.created',
  'role.updated',
  'role.deleted',
  'collection.failed',
  'collection.retrying',
  'collection.started',
  'schedule.created',
  'schedule.updated',
  'schedule.toggled',
  'schedule.deleted',
  'audit.exported',
  'connection.credentials_saved',
  'connection.disabled',
  'connection.verification_submitted',
  'dsp.owner_view_opened',
  'dsp.support_visibility_changed',
  'dsp.code_changed',
  'dsp.custom_id_changed',
  'dsp.feature_enabled',
  'dsp.feature_disabled',
  'dsp.feature_hidden',
  'dsp.feature_shown',
  'dsp.feature_beta',
  'dsp.ai_support_hidden',
  'dsp.ai_support_shown',
  'support.browser_opened',
  'settings.changed',
]);
const isSpoken = (action: string) =>
  spoken.has(action) || owners.some((owner) => owner.spoken?.includes(action));
/** What an event changed, without the facts its sentence spells out. */
export const edits = (event: AuditEvent) =>
  event.changes.filter((change) => !facts.has(change.field));
/** An event's detail where neither its edits nor its sentence say it; otherwise empty. */
export const unsaidDetail = (event: AuditEvent) =>
  edits(event).length || isSpoken(event.action) ? '' : event.detail;

const system = (event: AuditEvent) => !event.actorId && event.actorName === 'System';
// Inside a DSP the server names every platform owner this way.
export const support = (event: AuditEvent) =>
  !event.actorId && event.actorName === 'Platform support';
// Whatever a platform owner did reads quietly, their visits included. A member's visit is theirs to see.
export const quiet = (event: AuditEvent) =>
  support(event) || event.action === 'dsp.owner_view_opened';
const clockTime = (value: string) => timeOfDay(`2000-01-01T${value}:00Z`, 'UTC');
const words: AuditWords = { strong, day, clock: clockTime };
const phraseOf = (action: string) =>
  phrases[action] ?? owners.find((owner) => owner.phrases?.[action])?.phrases?.[action];
export function sentence(event: AuditEvent): Part[] {
  if (outcomes[event.action]) return outcome(event);
  const phrase = phraseOf(event.action)?.(event, words) ?? [title(event.action).toLowerCase()];
  return [quiet(event) ? event.actorName : strong(event.actorName), ' ', ...phrase];
}
export const plain = (parts: Part[]) =>
  parts.map((part) => (typeof part === 'string' ? part : part.strong)).join('');

const fields: Record<string, string> = {
  role: 'Role',
  name: 'Name',
  timezone: 'Timezone',
  collection: 'Collects',
  cadence: 'Repeats',
  interval: 'Every',
  backupRules: 'Rules',
  time: 'Time',
  enabled: 'Status',
  cause: 'With',
  abbreviation: 'Abbreviation',
  station: 'Station',
  access: 'Access',
  dsps: 'DSPs',
  expires: 'Expires',
};
// A field recorded by its label already, as a setting's change is, reads as it was recorded.
export const fieldLabel = (field: string) =>
  fields[field] ??
  owners.find((owner) => owner.fields?.[field])?.fields?.[field] ??
  (/^[a-z0-9_.]+$/.test(field) ? title(field) : field);
// A schedule's collection as its collector names it.
const scheduleLabel = (value: string) =>
  collections.find((collection) => collection.schedule === value)?.label;
function ownerValue(field: string, value: string) {
  for (const owner of owners) {
    const read = owner.value?.(field, value, words);
    if (read !== undefined) return read;
  }
  return undefined;
}
export function changeValue(field: string, value: string) {
  if (field === 'permission') return platformPermissionLabel(value) ?? title(value);
  if (field === 'enabled') return value === 'true' ? 'On' : 'Off';
  if (field === 'collection')
    return scheduleLabel(value) ?? ownerValue(field, value) ?? title(value);
  if (field === 'cadence') return title(value);
  if (field === 'interval') return `${value} min`;
  if (field === 'backupRules') return backupRulesText(value);
  const read = ownerValue(field, value);
  if (read !== undefined) return read;
  if (field === 'time' && /^\d{2}:\d{2}$/.test(value)) return clockTime(value);
  if (field === 'expires' && value !== 'never') return calendarDay(value);
  return value;
}
// A DSP's backup rules as the log keeps them, each as the Backups tab reads it.
function backupRulesText(value: string) {
  const rules = JSON.parse(value) as BackupRuleInput[];
  return rules
    .map((rule) => {
      const without = rule.skipped.map(backupContent);
      const left = without.length ? `, without ${without.join(', ')}` : '';
      return `${ruleText(rule)}, ${keepText(rule).toLowerCase()}${left}`;
    })
    .join('; ');
}
// What a backup can leave out, as its Backups tab names it.
const backupContent = (id: string) =>
  id === 'logins'
    ? 'saved logins'
    : id === 'pictures'
      ? 'pictures'
      : id.startsWith('feature.')
        ? featureLabel(id.slice('feature.'.length))
        : (connectionName(id) ?? id);
export function changeText(change: AuditChange) {
  const value = (side: string | null) => (side === null ? '' : changeValue(change.field, side));
  if (change.field === 'permission')
    return change.to === null ? `− ${value(change.from)}` : `+ ${value(change.to)}`;
  const label = fieldLabel(change.field);
  if (change.from === null) return `${label} ${value(change.to)}`;
  if (change.to === null) return `${label} ${value(change.from)} removed`;
  return `${label} ${value(change.from)} → ${value(change.to)}`;
}
export const failure = (event: AuditEvent) =>
  event.action.endsWith('.failed') || event.action === 'collection.retrying'
    ? (failures[event.detail]?.(connectionName(fact(event, 'provider')) ?? 'The provider') ??
      errorLabel(event.detail) ??
      (event.detail ? title(event.detail) : ''))
    : '';
// The second line: what changed, why it failed, or who asked.
export function notes(event: AuditEvent, platform: boolean): string[] {
  return [
    ...(platform && event.dspName && !views.has(event.action) && !event.action.startsWith('dsp.')
      ? [event.dspName]
      : []),
    ...(outcomes[event.action] && !system(event) ? [`Requested by ${event.actorName}`] : []),
    ...(event.action === 'collection.completed' && fact(event, 'duration')
      ? [elapsed(Number(fact(event, 'duration')))]
      : []),
    ...(event.action === 'audit.exported' && Number(event.detail)
      ? [
          `${Number(event.detail).toLocaleString('en-US')} ${event.detail === '1' ? 'event' : 'events'}`,
        ]
      : []),
    ...(event.action === 'collection.retrying' ? ['Retrying'] : []),
    ...(event.action === 'dsp.linked_view_opened' ? ['Platform owner access'] : []),
    ...(event.action === 'collection.failed' && Number.parseInt(fact(event, 'attempt')) > 1
      ? [`After ${Number.parseInt(fact(event, 'attempt'))} attempts`]
      : []),
    ...(fact(event, 'invitedBy') ? [`Invited by ${fact(event, 'invitedBy')}`] : []),
    ...owners.flatMap((owner) => owner.notes?.(event) ?? []),
  ];
}
