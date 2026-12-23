import { useEffect, useRef, useState } from 'react';
import { Check, Copy, Download, Image as ImageIcon, Share2 } from 'lucide-react';
import { toClipboard } from '../../../../core/shell/frontend/runtime/clipboard.js';
import { Modal } from '../../../../core/shell/frontend/ui/index.js';
import type { Shared } from './about.js';

function CopyText({ text, label }: { text: string; label: string }) {
  const [status, setStatus] = useState(label);
  const copy = async () => {
    try {
      await toClipboard(text);
      setStatus('Copied');
    } catch {
      setStatus('Retry copy');
    }
  };
  return (
    <button
      type="button"
      className={label === 'Copy result' ? 'primary' : undefined}
      onClick={() => void copy()}
    >
      {status === 'Copied' ? <Check size={17} /> : <Copy size={17} />}
      <span aria-live="polite">{status}</span>
    </button>
  );
}

function ImageShare({
  game,
  text,
  card,
}: {
  game: string;
  text: string;
  card: NonNullable<Shared['card']>;
}) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const [file, setFile] = useState<File>();
  const [failed, setFailed] = useState(false);
  const [status, setStatus] = useState('');
  useEffect(() => {
    let active = true;
    const draw = async () => {
      await document.fonts.load('700 32px Inter');
      const element = canvas.current;
      if (!active || !element) return;
      card.draw(element);
      element.toBlob((blob) => {
        if (!active) return;
        if (blob) setFile(new File([blob], `${game}-${card.number}.png`, { type: 'image/png' }));
        else setFailed(true);
      });
    };
    void draw().catch(() => {
      if (active) setFailed(true);
    });
    return () => {
      active = false;
    };
  }, [game, card]);
  function save() {
    if (!file) return;
    const link = document.createElement('a');
    link.href = URL.createObjectURL(file);
    link.download = file.name;
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 60000);
  }
  async function send(action: 'share' | 'copy') {
    if (!file) return;
    setStatus('');
    try {
      if (action === 'share') await navigator.share({ files: [file] });
      else {
        await navigator.clipboard.write([new ClipboardItem({ 'image/png': file })]);
        setStatus('Image copied');
      }
    } catch (e) {
      if (!(action === 'share' && e instanceof DOMException && e.name === 'AbortError'))
        setStatus(action === 'share' ? 'Couldn’t share image.' : 'Couldn’t copy image.');
    }
  }
  return (
    <>
      {failed ? (
        <pre>{text}</pre>
      ) : (
        <canvas ref={canvas} role="img" aria-label={text} width={1800} height={1200} />
      )}
      <div className="image-share-actions">
        {!failed && (
          <button type="button" className="primary" onClick={save} disabled={!file}>
            <Download size={17} />
            Save image
          </button>
        )}
        <CopyText label="Copy text" text={text} />
        {file && navigator.canShare?.({ files: [file] }) && (
          <button
            type="button"
            aria-label="Share image"
            title="Share image"
            onClick={() => void send('share')}
          >
            <Share2 size={18} />
          </button>
        )}
        {file &&
          typeof ClipboardItem !== 'undefined' &&
          typeof navigator.clipboard?.write === 'function' && (
            <button
              type="button"
              aria-label="Copy image"
              title="Copy image"
              onClick={() => void send('copy')}
            >
              <ImageIcon size={18} />
            </button>
          )}
      </div>
      {status && <span role="status">{status}</span>}
    </>
  );
}

export default function Share({
  game,
  result: { text, card },
  close,
}: {
  /** The game's name, which its card is saved under. */
  game: string;
  result: Shared;
  close: () => void;
}) {
  return (
    <Modal title="Share result" onClose={close}>
      <div className="games-share">
        {card ? (
          <ImageShare key={card.number} game={game} text={text} card={card} />
        ) : (
          <>
            <pre>{text}</pre>
            <CopyText text={text} label="Copy result" />
          </>
        )}
      </div>
    </Modal>
  );
}
