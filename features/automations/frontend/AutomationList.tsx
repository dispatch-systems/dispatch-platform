import { CalendarClock, Clock, Plus, Smartphone, Users } from 'lucide-react';
import type { Automation, AutomationsOverview, Covers } from '../api/index.js';
import { weekdays } from './Delivery.js';
import { SendTest } from './SendTest.js';
import { RunNow } from './RunNow.js';
import { Message } from './MessageBox.js';
import { amiss, clockTime, dayName, went, when } from './format.js';
import type { Showing } from './address.js';

/** Whom an automation writes to, in words. */
const days: Record<Covers, string> = {
  tomorrow: 'tomorrow',
  next_week: 'next week',
  this_week: 'this week',
};
export const audience = (backups: boolean, covers: Covers) =>
  'Everyone scheduled ' + days[covers] + (backups ? ' and backups' : '');

/** The DSP's automations, a card each, showing what it says. */
export function AutomationList({
  overview,
  zone,
  manages,
  onToggle,
  onRun,
  onOpen,
}: {
  overview: AutomationsOverview;
  zone: string;
  manages: boolean;
  onRun: (id: string) => void;
  onToggle: (automation: Automation, enabled: boolean) => void;
  onOpen: (next: Showing) => void;
}) {
  return (
    <div className="automations-grid">
      {overview.automations.map((automation) => {
        const template = overview.templates.find((each) => each.id === automation.template);
        const words = template?.words ?? [];
        const { last, options } = automation;
        const weekly = !!template && template.covers !== 'tomorrow';
        const d = options.delivery;
        const workspace = overview.workspaces.find((t) => t.id === d.team);
        const phone = overview.phones.find((each) => each.id === automation.phone);
        return (
          <article key={automation.id} className="automations-card">
            <div className="automations-card-head">
              <span className={`automations-tile${automation.enabled ? '' : ' off'}`}>
                <CalendarClock size={20} />
              </span>
              <button
                type="button"
                className="automations-name"
                onClick={() => onOpen({ view: manages ? 'edit' : 'history', id: automation.id })}
              >
                {automation.name}
              </button>
              {automation.sendAt && (
                <input
                  type="checkbox"
                  role="switch"
                  aria-label={`${automation.name} on`}
                  checked={automation.enabled}
                  disabled={!manages}
                  onChange={(event) => onToggle(automation, event.target.checked)}
                />
              )}
            </div>
            <div className="automations-facts">
              {template && (
                <>
                  <span>
                    <Clock size={16} />
                    {automation.sendAt ? (
                      <>
                        Every {weekly ? weekdays[options.weekday] : 'day'} at{' '}
                        {clockTime(automation.sendAt)}
                      </>
                    ) : (
                      'Manual only'
                    )}
                  </span>
                  <span>
                    <Users size={16} />
                    {audience(automation.backups, template.covers)}
                  </span>
                </>
              )}
              <span className={(d.method === 'sms' ? phone : workspace) ? '' : 'amiss'}>
                <Smartphone size={16} />
                {d.method !== 'sms' &&
                  'Slack · ' + (workspace?.name ?? 'Unavailable') + ' · ' + d.sender}
                {d.method === 'fallback' ? ' / ' : ''}
                {d.method !== 'slack' && (phone ? 'SMS · ' + phone.name : 'No phone chosen')}
              </span>
            </div>
            <div className="automations-says">
              <Message value={automation.message} words={words} />
            </div>
            <div className="automations-card-foot">
              {template && automation.sendAt && (
                <span>{automation.nextAt ? `Next: ${when(automation.nextAt, zone)}` : 'Off'}</span>
              )}
              {last && (
                <button
                  type="button"
                  className={`automations-last${amiss(last) ? ' amiss' : ''}`}
                  onClick={() => onOpen({ view: 'history', id: automation.id })}
                >
                  {dayName(last.day, zone)} · {went(last)}
                </button>
              )}
              {manages && (
                <div className="automations-actions">
                  <SendTest overview={overview} draft={automation} />
                  <RunNow automation={automation} onRun={onRun} />
                </div>
              )}
            </div>
          </article>
        );
      })}
      {manages && (
        <button
          type="button"
          className="automations-card automations-new"
          onClick={() => onOpen({ view: 'templates' })}
        >
          <Plus size={18} />
          New automation
        </button>
      )}
    </div>
  );
}
