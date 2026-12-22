import { useEffect, useRef, useState } from 'react';
import { Check, Copy, Download, Image as ImageIcon, Share2 } from 'lucide-react';
import { toClipboard } from '../../../../core/shell/frontend/runtime/clipboard.js';
import { Modal } from '../../../../core/shell/frontend/ui/index.js';
import { drawCard, shareText } from '../frames/huey/share.js';
import { CategoryCard, categoryText } from '../frames/categories/share.js';
import type { CategoryScore, ValidatedShare, PaletteScore } from './calls.js';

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

function PaletteShare({ result }: { result: PaletteScore }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const [file, setFile] = useState<File>();
  const [failed, setFailed] = useState(false);
  const [status, setStatus] = useState('');
  const text = shareText(result);
  useEffect(() => {
    let active = true;
    const draw = async () => {
      await document.fonts.load('700 32px Inter');
      const element = canvas.current;
      if (!active || !element) return;
      drawCard(element, result);
      element.toBlob((blob) => {
        if (!active) return;
        if (blob) setFile(new File([blob], `Huey-${result.number}.png`, { type: 'image/png' }));
        else setFailed(true);
      });
    };
    void draw().catch(() => {
      if (active) setFailed(true);
    });
    return () => {
      active = false;
    };
  }, [result]);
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
      <div className="palette-share-actions">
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

export default function Share({ result, close }: { result: ValidatedShare; close: () => void }) {
  return (
    <Modal title="Share result" onClose={close}>
      <div className="games-share">
        {typeof result === 'string' ? (
          <>
            <pre>{result}</pre>
            <CopyText text={result} label="Copy result" />
          </>
        ) : result.game === 'categories' ? (
          <CategoryShare result={result.score} />
        ) : (
          <PaletteShare result={result.score} />
        )}
      </div>
    </Modal>
  );
}

function CategoryShare({ result }: { result: CategoryScore }) {
  const [showText, toggle] = useState(false);
  const text = categoryText(result);
  return (
    <>
      {showText ? <pre>{text}</pre> : <CategoryCard result={result} />}
      <div className="categories-share-actions">
        <button type="button" onClick={() => toggle(!showText)}>
          {showText ? 'Show card' : 'Show text'}
        </button>
        <CopyText text={text} label="Copy result" />
      </div>
    </>
  );
}
