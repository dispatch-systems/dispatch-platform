import type { ButtonHTMLAttributes, ReactNode } from 'react';
import type { Sender } from '../../api/index.js';
import './message-run.css';

// A run of messages one after another from the same writer, as a conversation and a group show
// them: the writer's face beside the messages under their name, the other party's on the left
// (`in`) and the DSP's on the right (`out`), as the member chose in Message display; and under a
// message, when it was written and how it went.

export function MessageRun({
  direction,
  continues,
  face,
  sender,
  after,
  className,
  children,
}: {
  direction: 'in' | 'out';
  continues?: boolean;
  face: ReactNode;
  /** Whom it's by, above its messages, when that shows. */
  sender?: ReactNode;
  /** What shows beside the run, past its messages. */
  after?: ReactNode;
  /** What kind of run it is, beside its direction. */
  className?: string;
  children: ReactNode;
}) {
  return (
    <div
      className={['msg-group', direction, continues && 'continues', className]
        .filter(Boolean)
        .join(' ')}
    >
      {face}
      <div className="stack">
        {sender}
        {children}
      </div>
      {after}
    </div>
  );
}

/** Whether two of the DSP's runs are by the same sender, so the later one needn't name them. */
export const sameSender = (
  a: Pick<Sender, 'userId' | 'phoneId' | 'automationId' | 'name'> | null | undefined,
  b: Pick<Sender, 'userId' | 'phoneId' | 'automationId' | 'name'> | null | undefined,
) =>
  Boolean(a && b) &&
  a!.userId === b!.userId &&
  a!.phoneId === b!.phoneId &&
  a!.automationId === b!.automationId &&
  a!.name === b!.name;

/**
 * Whom a run is by: their name, when it began while the messages are plain (`at`), and what else
 * goes with it; a button doing `onClick`, when given.
 */
export function SenderLine({
  name,
  at,
  onClick,
  children,
}: {
  name: ReactNode;
  at?: ReactNode;
  onClick?: () => void;
  children?: ReactNode;
}) {
  const line = (
    <>
      <span className="sender-name">{name}</span>
      {at && <span className="sent-at">{at}</span>}
      {children}
    </>
  );
  return onClick ? (
    <button className="sender" onClick={onClick}>
      {line}
    </button>
  ) : (
    <div className="sender">{line}</div>
  );
}

/** A run's face as a button, left out of Tab's order: the name it's beside reaches it. */
export function FaceButton({
  label,
  children,
  ...button
}: { label: string; children: ReactNode } & ButtonHTMLAttributes<HTMLButtonElement>) {
  return (
    <button className="face-button" tabIndex={-1} aria-label={label} {...button}>
      {children}
    </button>
  );
}

/** Under a message: when it was written, while `time` shows, and how it went (`children`); with
 * neither, nothing, or an empty line to keep its `room`. */
export function MessageMeta({
  identity,
  time,
  room,
  children,
}: {
  identity?: string;
  time?: ReactNode;
  room?: boolean;
  children?: ReactNode;
}) {
  if (!time && !children && !room) return null;
  return (
    <div className="meta" data-message-id={identity} data-message-part="meta">
      {time && (
        <span className="at">
          {time}
          {children && ' · '}
        </span>
      )}
      {children}
    </div>
  );
}
