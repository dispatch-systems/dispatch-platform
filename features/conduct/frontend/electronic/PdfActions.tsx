import { useEffect, useState } from 'react';
import { Download, FileText } from 'lucide-react';
import { ErrorBox } from '../../../../core/shell/frontend/ui/index.js';
import { completed, employeePdf } from '../../api/electronic.js';

export function PdfActions({
  id,
  receipt,
  session,
}: {
  id?: string;
  receipt?: string;
  session?: string;
}) {
  const [url, setUrl] = useState('');
  const [error, setError] = useState('');
  const [retry, setRetry] = useState(0);
  useEffect(() => {
    let active = true;
    let object = '';
    setError('');
    const pdf = id ? completed(id) : employeePdf(receipt ? { receipt } : { session: session! });
    void pdf.then(
      (blob) => {
        if (active) {
          object = URL.createObjectURL(blob);
          setUrl(object);
        }
      },
      (cause: Error) => {
        if (active) setError(cause.message);
      },
    );
    return () => {
      active = false;
      if (object) URL.revokeObjectURL(object);
    };
  }, [id, receipt, session, retry]);
  if (error)
    return (
      <>
        <ErrorBox message={error} />
        <button type="button" onClick={() => setRetry(retry + 1)}>
          Retry PDF
        </button>
      </>
    );
  if (!url) return <span role="status">Preparing PDF…</span>;
  return (
    <div className="conduct-pdf">
      <a href={url} target="_blank" rel="noreferrer">
        <FileText size={16} />
        {session ? 'View original' : 'View copy'}
      </a>
      {!session && (
        <a href={url} download="Corrective Action Notice.pdf">
          <Download size={16} />
          Download PDF
        </a>
      )}
    </div>
  );
}
