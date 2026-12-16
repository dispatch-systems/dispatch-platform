import { CalendarClock, ChevronRight, MessageSquare, Send, Users } from 'lucide-react';
import type { AutomationInput, AutomationsOverview, Preview } from '../api/index.js';
import { weekdays } from './Delivery.js';
import { clockTime, sendTimes } from './format.js';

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
  value,
  overview,
  preview,
  weekly,
  go,
}: {
  value: AutomationInput;
  overview: AutomationsOverview;
  preview?: Preview;
  weekly: boolean;
  go: (page: Page) => void;
}) {
  const { options, sendAt, backups, message } = value;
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

interface ScheduleProps {
  weekly: boolean;
  initial: string;
  value: AutomationInput;
  count?: number;
  setTime: (time: string) => void;
  setDay: (day: number) => void;
  setBackups: (on: boolean) => void;
}
export function Schedule({
  weekly,
  initial,
  value,
  count,
  setTime,
  setDay,
  setBackups,
}: ScheduleProps) {
  return (
    <>
      <div className="automations-method">
        <button aria-pressed={!!value.sendAt} onClick={() => setTime(initial)}>
          Scheduled
        </button>
        <button aria-pressed={!value.sendAt} onClick={() => setTime('')}>
          Manual only
        </button>
      </div>
      {value.sendAt && (
        <div className="automations-time">
          {weekly ? (
            <label>
              Send every
              <select
                value={value.options.weekday}
                onChange={(e) => setDay(Number(e.target.value))}
              >
                {weekdays.map((day, i) => (
                  <option key={day} value={i}>
                    {day}
                  </option>
                ))}
              </select>
            </label>
          ) : null}
          <label>
            {weekly ? 'At' : 'Send every day at'}
            <select
              aria-label="Time"
              value={value.sendAt}
              onChange={(e) => setTime(e.target.value)}
            >
              {sendTimes(initial).map((time) => (
                <option key={time} value={time}>
                  {clockTime(time)}
                </option>
              ))}
            </select>
          </label>
        </div>
      )}
      <div className="automations-audience">
        <h2>Recipients</h2>
        <div className="automations-between">
          Drivers scheduled {weekly ? 'next week' : 'tomorrow'}
          {count !== undefined && (
            <span className="automations-pill">
              {count} {count === 1 ? 'driver' : 'drivers'}
            </span>
          )}
        </div>
        <label className="automations-check">
          <input
            type="checkbox"
            checked={value.backups}
            onChange={(e) => setBackups(e.target.checked)}
          />
          Include backups
        </label>
      </div>
    </>
  );
}
