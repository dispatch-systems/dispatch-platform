import { useRef, useState, type PointerEvent } from 'react';
import { Check, PenLine, Type } from 'lucide-react';
import { ConfirmDialog, ErrorBox } from '../../../../core/shell/frontend/ui/index.js';
import { useAction } from '../../../../core/shell/frontend/runtime/useAction.js';
import { respond } from '../../api/client.js';
import { type Ink, type Receipt } from '../../api/electronic.js';
import { acknowledgement } from '../notice/wording.js';
import { extend, point } from './ink.js';

function SignaturePad({
  ink,
  change,
}: {
  ink: Ink;
  change: (update: (previous: Ink) => Ink) => void;
}) {
  const pointer = useRef<number | null>(null);
  function draw(e: PointerEvent<SVGSVGElement>, start = false) {
    if (pointer.current !== e.pointerId) return;
    const next = point(e.clientX, e.clientY, e.currentTarget.getBoundingClientRect());
    change((previous) => extend(previous, next, start));
  }
  const cancel = (e: PointerEvent<SVGSVGElement>) => {
    if (pointer.current === e.pointerId) {
      pointer.current = null;
      change((previous) => previous.slice(0, -1));
    }
  };
  return (
    <svg
      className="notice-ink"
      viewBox="0 0 300 100"
      role="img"
      aria-label="Draw your signature"
      onPointerDown={(e) => {
        if (pointer.current !== null || e.button !== 0 || ink.flat().length >= 2048) return;
        e.currentTarget.setPointerCapture(e.pointerId);
        pointer.current = e.pointerId;
        draw(e, true);
      }}
      onPointerMove={(e) => draw(e)}
      onPointerUp={(e) => {
        if (e.pointerId === pointer.current) {
          draw(e);
          pointer.current = null;
        }
      }}
      onPointerCancel={cancel}
      onLostPointerCapture={cancel}
    >
      {ink.map((line, index) => (
        <polyline
          key={index}
          points={line.map((p) => p.join(',')).join(' ')}
          fill="none"
          stroke="currentColor"
          strokeWidth="1.7"
          strokeLinecap="round"
          strokeLinejoin="round"
        />
      ))}
    </svg>
  );
}

export function ResponseForm({
  session,
  done,
  back,
}: {
  session: string;
  done: (copy: Receipt, refused: boolean) => void;
  back: () => void;
}) {
  const [typed, setTyped] = useState('');
  const [draw, setDraw] = useState(true);
  const [ink, setInk] = useState<Ink>([]);
  const [comments, setComments] = useState('');
  const [ack, setAck] = useState(false);
  const [confirm, setConfirm] = useState(false);
  const ready = ack && (draw ? ink.some((line) => line.length > 1) : !!typed.trim());
  const save = useAction(
    async (refused: boolean) => {
      const copy = await respond(session, {
        action: refused ? 'refuse' : 'sign',
        comments,
        typed: !refused && !draw ? typed : '',
        strokes: !refused && draw ? ink : [],
        acknowledged: !refused && ack,
        confirmed: refused,
      });
      setConfirm(false);
      done(copy, refused);
    },
    { inline: true },
  );
  return (
    <div className="notice-fields">
      <button type="button" className="text-button" disabled={save.busy} onClick={back}>
        Back to writeup
      </button>
      <h1>Your response</h1>
      <label>
        Employee comments (optional)
        <textarea
          value={comments}
          maxLength={240}
          rows={3}
          disabled={save.busy}
          onChange={(e) => setComments(e.target.value)}
        />
      </label>
      <div className="notice-toggle">
        <button type="button" aria-pressed={draw} onClick={() => setDraw(true)}>
          <PenLine size={16} />
          Draw
        </button>
        <button type="button" aria-pressed={!draw} onClick={() => setDraw(false)}>
          <Type size={16} />
          Type
        </button>
        {draw && (
          <button type="button" className="text-button" onClick={() => setInk([])}>
            Clear
          </button>
        )}
      </div>
      {draw ? (
        <SignaturePad ink={ink} change={setInk} />
      ) : (
        <label>
          Electronic signature
          <input
            value={typed}
            maxLength={80}
            placeholder="Full name"
            autoComplete="name"
            onChange={(e) => setTyped(e.target.value)}
          />
        </label>
      )}
      <label className="notice-check">
        <input type="checkbox" checked={ack} onChange={(e) => setAck(e.target.checked)} />
        {acknowledgement}
      </label>
      {!confirm && <ErrorBox message={save.error} />}
      <button
        type="button"
        className="primary"
        disabled={!ready || save.busy}
        onClick={() => void save.run(false)}
      >
        <Check size={18} />
        Sign electronically
      </button>
      <button
        type="button"
        disabled={save.busy}
        onClick={() => {
          save.clear();
          setConfirm(true);
        }}
      >
        Refuse to sign
      </button>
      {confirm && (
        <ConfirmDialog
          title="Refuse to sign?"
          confirm="Confirm refusal"
          tone="danger"
          busy={save.busy}
          onCancel={() => setConfirm(false)}
          onConfirm={() => void save.run(true)}
        >
          <ErrorBox message={save.error} />
        </ConfirmDialog>
      )}
    </div>
  );
}
