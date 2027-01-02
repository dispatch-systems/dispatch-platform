import { useEffect, useState } from 'react';
import { CircleCheck, FileText, LockKeyhole } from 'lucide-react';
import { ErrorBox } from '../../../../core/shell/frontend/ui/index.js';
import { deviceTimezone, timeOfDay } from '../../../../core/shell/frontend/lib/format.js';
import { useAction } from '../../../../core/shell/frontend/runtime/useAction.js';
import { unlock } from '../../api/client.js';
import { type Review, type Receipt } from '../../api/electronic.js';
import { printedDay, tierName, finalNote } from '../tiers.js';
import { consequences, disclaimer, sections, title } from '../notice/wording.js';
import { PdfActions } from './PdfActions.js';
import { ResponseForm } from './Response.js';
import './employee.css';

function Pin({ link, opened }: { link: string; opened: (data: Receipt | Review) => void }) {
  const [pin, setPin] = useState('');
  const open = useAction(
    async () => {
      opened(await unlock(link, pin));
    },
    { inline: true },
  );
  return (
    <form
      className="notice-fields notice-pin"
      onSubmit={(e) => {
        e.preventDefault();
        if (!open.busy && pin.length === 4) void open.run();
      }}
    >
      <LockKeyhole size={28} />
      <h1>Enter PIN</h1>
      <div className="notice-digits">
        {[0, 1, 2, 3].map((i) => (
          <span key={i} aria-hidden="true" data-current={pin.length === i}>
            {pin[i]}
          </span>
        ))}
        <input
          aria-label="PIN"
          inputMode="numeric"
          pattern="[0-9]{4}"
          autoComplete="one-time-code"
          value={pin}
          disabled={open.busy}
          onChange={(e) => {
            setPin(e.target.value.replace(/\D/g, '').slice(0, 4));
            open.clear();
          }}
        />
      </div>
      <ErrorBox message={open.error} />
      <button className="primary" type="submit" disabled={pin.length !== 4 || open.busy}>
        Open writeup
      </button>
    </form>
  );
}

function Notice({ review, next }: { review: Review; next: () => void }) {
  const w = review.notice;
  return (
    <article className="notice-fields">
      <FileText size={24} />
      <h1>{title}</h1>
      <dl>
        {[
          ['Employee', w.personName],
          ['Date', printedDay(w.writtenOn)],
          ['Supervisor', w.supervisorName],
          ['Type', `${tierName[w.tier]} ${finalNote(w.finalKind, w.suspension)}`],
        ].map(([label, value]) => (
          <div key={label}>
            <dt>{label}</dt>
            <dd>{value}</dd>
          </div>
        ))}
      </dl>
      <p className="notice-fine">{disclaimer.join(' ')}</p>
      {(['statement', 'prior', 'plan', 'consequences'] as const).map((key, i) => (
        <section key={key}>
          <h2>
            {i + 1}. {sections[key]}
          </h2>
          <p>{key === 'consequences' ? consequences.join(' ') : w[key]}</p>
        </section>
      ))}
      <PdfActions session={review.session} />
      <button type="button" className="primary" onClick={next}>
        Continue to response
      </button>
    </article>
  );
}

function Download({ copy, outcome }: { copy: Receipt; outcome?: string }) {
  const [expired, setExpired] = useState(false);
  useEffect(() => {
    const timer = setTimeout(() => setExpired(true), Math.max(0, copy.expires - Date.now()));
    return () => clearTimeout(timer);
  }, [copy.expires]);
  return (
    <div className="notice-fields">
      <CircleCheck size={32} />
      <h1>{outcome ?? 'Completed writeup'}</h1>
      {expired ? (
        <p>Download expired</p>
      ) : (
        <>
          <PdfActions receipt={copy.receipt} />
          <time>
            Available until {timeOfDay(new Date(copy.expires).toISOString(), deviceTimezone())}
          </time>
        </>
      )}
    </div>
  );
}

export function EmployeePage({ link }: { link: string }) {
  const [data, setData] = useState<Receipt | Review>();
  const [reply, setReply] = useState(false);
  const [outcome, setOutcome] = useState<string>();
  useEffect(() => {
    window.scrollTo(0, 0);
  }, [reply, data]);
  return (
    <main className="notice-page">
      {!data ? (
        <Pin link={link} opened={setData} />
      ) : 'receipt' in data ? (
        <Download copy={data} outcome={outcome} />
      ) : (
        <>
          {!reply && <Notice review={data} next={() => setReply(true)} />}
          <div hidden={!reply}>
            <ResponseForm
              session={data.session}
              back={() => setReply(false)}
              done={(copy, refused) => {
                setOutcome(refused ? 'Refused to sign' : 'Signed electronically');
                setData(copy);
              }}
            />
          </div>
        </>
      )}
    </main>
  );
}
