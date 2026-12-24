import type { ReactNode } from 'react';
import type { AutomationsOverview, Word } from '../api/index.js';
import { Delivery } from './Delivery.js';
import { missing, type Change, type Draft } from './draft.js';
import { clockTime, sendTimes, weekdays } from './format.js';
import { MessageBox } from './MessageBox.js';
import { Drivers, Example, RecipientList, ScheduleState, type Reading } from './Review.js';
import type { Page } from './Setup.js';

// The editor's steps, each drawing its part of the draft.

interface StepProps {
  draft: Draft;
  change: Change;
}

export function ScheduleStep({ draft, change, weekly }: StepProps & { weekly: boolean }) {
  const { manual, time, backups, options } = draft;
  return (
    <>
      <div className="automations-method">
        <button aria-pressed={!manual} onClick={() => change({ manual: false })}>
          Scheduled
        </button>
        <button aria-pressed={manual} onClick={() => change({ manual: true })}>
          Manual only
        </button>
      </div>
      {!manual && (
        <div className="automations-time">
          {weekly ? (
            <label>
              Send every
              <select
                value={options.weekday}
                onChange={(e) =>
                  change({ options: { ...options, weekday: Number(e.target.value) } })
                }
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
              value={time}
              onChange={(e) => change({ time: e.target.value })}
            >
              {sendTimes(time).map((each) => (
                <option key={each} value={each}>
                  {clockTime(each)}
                </option>
              ))}
            </select>
          </label>
        </div>
      )}
      <label className="automations-check">
        <input
          type="checkbox"
          checked={backups}
          onChange={(e) => change({ backups: e.target.checked })}
        />
        Include backups
      </label>
    </>
  );
}

export function DeliveryStep({
  draft: { options },
  change,
  overview,
  reading,
}: StepProps & { overview: AutomationsOverview; reading: Reading }) {
  return (
    <>
      <Delivery
        overview={overview}
        value={options.delivery}
        onChange={(delivery) => change({ options: { ...options, delivery } })}
      />
      <RecipientList reading={reading} />
    </>
  );
}

export function MessageStep({
  draft: { message, options },
  change,
  words,
  weekly,
  reading,
}: StepProps & { words: Word[]; weekly: boolean; reading: Reading }) {
  return (
    <>
      <MessageBox
        value={message}
        words={words}
        disabled={false}
        onChange={(message) => change({ message })}
      />
      {weekly && (
        <div className="automations-format">
          <label className="automations-check">
            <input
              type="checkbox"
              checked={options.names}
              onChange={(e) => change({ options: { ...options, names: e.target.checked } })}
            />
            Shift names
          </label>
          <label className="automations-check">
            <input
              type="checkbox"
              checked={options.daysOff}
              onChange={(e) => change({ options: { ...options, daysOff: e.target.checked } })}
            />
            Days off
          </label>
        </div>
      )}
      <RecipientList reading={reading} />
      <Example options={options} reading={reading} />
    </>
  );
}

export function DriversStep({
  draft: { options },
  change,
  overview,
  weekly,
  reading,
}: StepProps & { overview: AutomationsOverview; weekly: boolean; reading: Reading }) {
  return (
    <>
      <ScheduleState {...reading} />
      {reading.preview && (
        <Drivers
          rows={reading.rows}
          overview={overview}
          options={options}
          update={(options) => change({ options })}
          weekly={weekly}
        />
      )}
    </>
  );
}

export function ReviewStep({
  draft,
  change,
  overview,
  reading,
  go,
  inspect,
  test,
}: StepProps & {
  overview: AutomationsOverview;
  reading: Reading;
  go: (page: Page) => void;
  inspect: (code: string) => void;
  /** The button that sends a test. */
  test: ReactNode;
}) {
  const { message, sender } = missing(draft, overview);
  return (
    <>
      <RecipientList reading={reading} expanded show={() => go('Drivers')} inspect={inspect} />
      <Example options={draft.options} reading={reading} />
      {message && (
        <button className="text-button" onClick={() => go('Message')}>
          Write a message
        </button>
      )}
      {sender && (
        <button className="text-button" onClick={() => go(sender)}>
          Choose a sender
        </button>
      )}
      <div className="automations-between">
        {!draft.manual && (
          <label className="automations-on">
            <input
              type="checkbox"
              role="switch"
              checked={draft.enabled}
              onChange={(event) => change({ enabled: event.target.checked })}
            />
            Enable automation
          </label>
        )}
        {test}
      </div>
    </>
  );
}
