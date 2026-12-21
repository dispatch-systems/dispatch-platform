import { Check, Copy } from 'lucide-react';
import { useState } from 'react';
import { toClipboard } from '../../../../core/shell/frontend/runtime/clipboard.js';
import { Modal } from '../../../../core/shell/frontend/ui/index.js';

export function Share({ text, close }: { text: string; close: () => void }) {
  const [status, setStatus] = useState('Copy result');
  const copy = async () => {
    try {
      await toClipboard(text);
      setStatus('Copied');
    } catch {
      setStatus('Retry copy');
    }
  };
  return (
    <Modal title="Share result" onClose={close}>
      <div className="games-share">
        <pre>{text}</pre>
        <button className="primary" type="button" onClick={() => void copy()}>
          {status === 'Copied' ? <Check size={17} /> : <Copy size={17} />}
          <span aria-live="polite">{status}</span>
        </button>
      </div>
    </Modal>
  );
}
