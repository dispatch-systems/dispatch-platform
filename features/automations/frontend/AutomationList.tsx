import { CalendarClock, Clock, Plus, Smartphone, Users } from 'lucide-react';
import type { Automation, AutomationsOverview } from '../api/index.js';
import { Message } from './MessageBox.js';
import { amiss, clockTime, dayName, went, when } from './format.js';
import type { Showing } from './address.js';

/** Whom an automation writes to, in words. */
export const audience = (backups: boolean) =>
  backups ? 'Everyone scheduled tomorrow and backups' : 'Everyone scheduled tomorrow';

/** The DSP's automations, a card each, showing what it says. */
export function AutomationList({
  overview,
  zone,
  manages,
  onToggle,
  onOpen,
}: {
  overview: AutomationsOverview;
  zone: string;
  manages: boolean;
  onToggle: (automation: Automation, enabled: boolean) => void;
  onOpen: (next: Showing) => void;
}) {
  return (
    <div className="automations-grid">
      {overview.automations.map((automation) => {
        const words =
          overview.templates.find((template) => template.id === automation.template)?.words ?? [];
        const { last } = automation;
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
              <input
                type="checkbox"
                role="switch"
                aria-label={`${automation.name} on`}
                checked={automation.enabled}
                disabled={!manages}
                onChange={(event) => onToggle(automation, event.target.checked)}
              />
            </div>
            <div className="automations-facts">
              <span>
                <Clock size={16} />
                Every day at {clockTime(automation.sendAt)}
              </span>
              <span>
                <Users size={16} />
                {audience(automation.backups)}
              </span>
              <span className={phone ? '' : 'amiss'}>
                <Smartphone size={16} />
                {phone ? phone.name : 'No phone chosen'}
              </span>
            </div>
            <div className="automations-says">
              <Message value={automation.message} words={words} />
            </div>
            <div className="automations-card-foot">
              <span>{automation.nextAt ? `Next: ${when(automation.nextAt, zone)}` : 'Off'}</span>
              {last && (
                <button
                  type="button"
                  className={`automations-last${amiss(last) ? ' amiss' : ''}`}
                  onClick={() => onOpen({ view: 'history', id: automation.id })}
                >
                  {dayName(last.day, zone)} · {went(last)}
                </button>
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
