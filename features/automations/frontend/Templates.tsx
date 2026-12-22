import { CalendarClock } from 'lucide-react';
import type { Template } from '../api/index.js';

/** The templates an automation is made from, under each one's section, as it would read. */
export function Templates({
  templates,
  onUse,
}: {
  templates: readonly Template[];
  onUse: (template: Template) => void;
}) {
  const groups = [...new Set(templates.map((template) => template.group))];
  return (
    <>
      {groups.map((group) => (
        <section key={group} className="automations-group">
          <h2>{group}</h2>
          <div className="automations-grid">
            {templates
              .filter((template) => template.group === group)
              .map((template) => (
                <article key={template.id} className="automations-card">
                  <div className="automations-card-head">
                    <span className="automations-tile">
                      <CalendarClock size={20} />
                    </span>
                    <span className="automations-name">{template.name}</span>
                    <button type="button" onClick={() => onUse(template)}>
                      Use
                    </button>
                  </div>
                  <div className="automations-sample">{template.sample}</div>
                </article>
              ))}
          </div>
        </section>
      ))}
    </>
  );
}
