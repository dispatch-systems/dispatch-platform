import { phoneText } from '../../../core/shell/frontend/lib/format.js';
import type {
  AutomationsOverview,
  Channel,
  Destination,
  Options,
  PreviewPerson,
} from '../api/index.js';

// Whom an automation reaches, and how.

/** How someone is reached, or the reason they are skipped, as `reasons` words it. */
export type Reach = { channel: Channel; skipped: null } | { channel: null; skipped: string };

/** Whether anything can be sent as `d` says: from a connected workspace, phone or both. */
export function available(d: Destination, overview: AutomationsOverview) {
  return (
    (d.method === 'sms' ||
      (Boolean(d.sender.trim()) && overview.workspaces.some((t) => t.id === d.team))) &&
    (d.method === 'slack' || overview.phones.some((p) => p.id === d.phone))
  );
}

/** Why `person` can't be texted at `number`, or at any number where none is chosen. */
export function unavailable(person: PreviewPerson, number: string) {
  if (!number) return person.numberIssue ?? 'no_number';
  return Object.hasOwn(person.blockedNumbers, number)
    ? (person.blockedNumbers[number] ?? 'number_changed')
    : 'number_changed';
}

const by = (channel: Channel): Reach => ({ channel, skipped: null });
const skip = (skipped: string): Reach => ({ channel: null, skipped });

/** How `p` is reached as `d` says. */
export function reach(d: Destination, p: PreviewPerson, overview: AutomationsOverview): Reach {
  if (!p.text.trim()) return skip('empty_message');
  if (Array.from(p.text).length > 1000) return skip('too_long');
  if (d.method !== 'sms') {
    if (!d.sender.trim()) return skip('no_sender');
    if (!overview.workspaces.some((t) => t.id === d.team)) return skip('no_workspace');
    const matched = p.accounts.filter(
      (a) => a.team === d.team && (!d.account || a.id === d.account),
    );
    if (matched.length === 1) return by('slack');
    if (matched.length > 1) return skip('choose_account');
    if (d.method !== 'fallback' || d.account) return skip('no_account');
  }
  if (!overview.phones.some((t) => t.id === d.phone)) return skip('no_sender');
  if (!p.numbers.some((n) => !d.number || d.number === n.id)) return skip(unavailable(p, d.number));
  return by(d.method === 'fallback' ? 'fallback' : 'sms');
}

/** Each of `people` with how they are reached: by their own delivery, else the automation's. */
export function recipients(
  people: PreviewPerson[],
  options: Options,
  overview: AutomationsOverview,
) {
  const custom = new Map(options.overrides.map((o) => [o.code, o.delivery]));
  return people.map((person, index) => {
    const override = person.code ? custom.get(person.code) : undefined;
    const d = override ?? options.delivery;
    const reached = reach(d, person, overview);
    const slack = reached.channel === 'slack';
    const phone = overview.phones.find((p) => p.id === d.phone);
    const offline = !!reached.channel && !slack && phone?.online === false;
    const team = overview.workspaces.find((t) => t.id === d.team);
    const account = person.accounts.find(
      (a) => a.team === d.team && (!d.account || d.account === a.id),
    );
    const number = person.numbers.find((n) => !d.number || d.number === n.id);
    const destination = slack ? account?.label : number?.label;
    const sender = slack
      ? d.sender.trim() + ' · ' + team?.name
      : phone && phone.name + ' · ' + phoneText(phone.number);
    return {
      person,
      id: person.code ?? String(index),
      custom: !!override,
      d,
      ...reached,
      offline,
      destination,
      source: slack ? team?.name : phone?.number,
      mayTest: slack ? overview.mayChat : phone?.mayText,
      sender,
    };
  });
}
export type Rows = ReturnType<typeof recipients>;
