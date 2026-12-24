import type { ReactNode, Ref } from 'react';
import { ArrowLeft, ArrowRight, Check } from 'lucide-react';
import { KEYS } from './shortcuts.js';
import type { OpensProfile } from './usePanel.js';
import { Wait } from './Wait.js';
import './pane-head.css';

// The head of what's open, a conversation or a group: the way back to the list, on a phone; who
// it's with, by their face and name, what's said of them, and while it waits how long, which opens
// their profile or its people where there's one; what else can be done with it; and while it
// waits, Done, by its word, or once it's answered, Next waiting while another does. Each names its
// key. On a phone, or as narrow, who it's with keeps the head's line, and how long it waits and
// Done, or Next waiting, are a line of their own under what shows under the head.

export function PaneHead({
  face,
  name,
  about,
  waits,
  waitingSince,
  now,
  who,
  open,
  opens,
  back,
  done,
  next,
  actions,
  narrow,
  under,
}: {
  /** Whom it's with, by their face; none until it's read. */
  face?: ReactNode;
  name?: string;
  /** What's said of them: what they do and where, their number, or a driver's route today. */
  about?: ReactNode;
  /** Whether it waits on an answer, which Done marks it answered without. */
  waits: boolean;
  /** Since when it waits, as its wait shows. */
  waitingSince: number | null;
  now: number;
  /** Who it's with, as a button, which focus goes back to as the profile closes. */
  who?: Ref<HTMLButtonElement>;
  /** Whether their profile is open. */
  open: boolean;
  /** What opens their profile; none where there's no profile to open. */
  opens?: Partial<OpensProfile>;
  back: () => void;
  /** Done, while it waits: it shows as done at once. */
  done: () => void;
  /** Opens the one waiting longest of the section shown, while another waits. */
  next?: () => void;
  /** What else can be done with it, before Done. */
  actions?: ReactNode;
  /** Whether it's as narrow as on a phone. */
  narrow: boolean;
  /** What shows under the head, as whom it's with's other conversations. */
  under?: ReactNode;
}) {
  const wait = waitingSince !== null && <Wait since={waitingSince} now={now} words />;
  const turn = waits ? (
    <button
      onClick={done}
      aria-label="Done"
      aria-keyshortcuts={KEYS.done}
      title={`Done (${KEYS.done})`}
    >
      <Check size={15} />
      <span>Done</span>
    </button>
  ) : (
    next && (
      <button
        onClick={next}
        aria-label="Next waiting"
        aria-keyshortcuts={KEYS.waiting}
        title={`Next waiting (${KEYS.waiting})`}
      >
        <span>Next waiting</span>
        <ArrowRight size={15} />
      </button>
    )
  );
  // Beside who it's with, but where it's narrow, they're a line of their own.
  const waitBeside = !narrow && wait;
  const turnBeside = !narrow && turn;
  const shown = name !== undefined && (
    <>
      {face}
      <span>
        <strong>{name}</strong>
        {(about || waitBeside) && (
          <small>
            {about && (
              <span className="about">
                {about}
                {waitBeside && ' ·'}
              </span>
            )}
            {waitBeside}
          </small>
        )}
      </span>
    </>
  );
  return (
    <>
      <header className="thread-head">
        <button className="icon-button back" aria-label="Back" onClick={back}>
          <ArrowLeft size={18} />
        </button>
        {shown &&
          (opens ? (
            <button ref={who} className={open ? 'who open' : 'who'} {...opens}>
              {shown}
            </button>
          ) : (
            <div className="who">{shown}</div>
          ))}
        {(actions || turnBeside) && (
          <div className="actions">
            {actions}
            {turnBeside}
          </div>
        )}
      </header>
      {under}
      {narrow && (wait || turn) && (
        <div className="thread-turn">
          {wait}
          {turn}
        </div>
      )}
    </>
  );
}
