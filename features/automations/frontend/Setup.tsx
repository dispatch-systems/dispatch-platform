import { CalendarClock, ChevronRight, MessageSquare, Send, Users } from 'lucide-react';
import type { AutomationsOverview, Preview } from '../api/index.js';
import { weekdays } from './Delivery.js';
import { inputOf, type Draft } from './draft.js';
import { clockTime } from './format.js';

export const steps = ['Schedule', 'Delivery', 'Message', 'Review'] as const;
export type Step = (typeof steps)[number];
export type Page = Step | 'Summary' | 'Drivers';

export function Progress({ step, go }: { step: Page; go: (page: Page) => void }) {
  return (
    <nav className="automations-steps" aria-label="Automation setup">
      {steps.map((title, i) => (
        <button
          key={title}
          aria-current={step === title ? 'step' : undefined}
          onClick={() => go(title)}
        >
          <span aria-hidden="true">{i + 1}</span>
          {title}
        </button>
      ))}
    </nav>
  );
}

export function Summary({
  draft,
  overview,
  preview,
  weekly,
  go,
}: {
  draft: Draft;
  overview: AutomationsOverview;
  preview?: Preview;
  weekly: boolean;
  go: (page: Page) => void;
}) {
  const { options, sendAt, backups, message } = inputOf(draft);
  const d = options.delivery;
  const phone = overview.phones.find((p) => p.id === d.phone);
  const workspace = overview.workspaces.find((t) => t.id === d.team);
  const delivery =
    d.method === 'sms'
      ? 'SMS · ' + (phone?.name ?? 'Choose a phone')
      : [
          'Slack DM',
          workspace?.name ?? 'Choose workspace',
          d.sender,
          d.method === 'fallback' ? 'SMS fallback' : '',
        ]
          .filter(Boolean)
          .join(' · ');
  const count = options.overrides.length;
  const drivers = preview?.read ? preview.people.length + ' scheduled' : '';
  const example = preview?.people[0]?.text ?? preview?.example ?? message;
  const rows = [
    {
      label: 'Schedule',
      icon: CalendarClock,
      detail:
        (sendAt
          ? 'Every ' + (weekly ? weekdays[options.weekday] : 'day') + ' at ' + clockTime(sendAt)
          : 'Manual only') + (backups ? ' · Includes backups' : ''),
    },
    { label: 'Delivery', icon: Send, detail: delivery },
    {
      label: 'Message',
      icon: MessageSquare,
      detail: example.trim().split('\n')[0] || 'Write message',
    },
    {
      label: 'Drivers',
      icon: Users,
      detail: [drivers, count ? count + ' custom' : ''].filter(Boolean).join(' · '),
    },
  ] as const;
  return (
    <div className="automations-list">
      {rows.map(({ label, icon: Icon, detail }) => (
        <button key={label} onClick={() => go(label)}>
          <Icon size={20} />
          <span>
            {label}
            {detail && <small>{detail}</small>}
          </span>
          <ChevronRight size={18} />
        </button>
      ))}
    </div>
  );
}
