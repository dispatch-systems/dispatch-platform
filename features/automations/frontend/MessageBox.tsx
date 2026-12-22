import { useLayoutEffect, useRef } from 'react';
import { Plus } from 'lucide-react';
import type { Word } from '../api/index.js';
import { parts } from './format.js';

/** A word drawn where a message holds it: one piece, removed whole. */
function chip(word: Word) {
  const span = document.createElement('span');
  span.className = 'automations-word';
  span.contentEditable = 'false';
  span.dataset.word = word.id;
  span.textContent = word.label;
  return span;
}
/** The message a box holds, each word's chip as `{id}`. */
const read = (box: Node): string =>
  [...box.childNodes]
    .map((node) =>
      node instanceof HTMLElement
        ? node.dataset.word
          ? `{${node.dataset.word}}`
          : read(node)
        : (node.textContent ?? ''),
    )
    .join('');

/**
 * Where a message is written: its words as chips among the text, and a button for each word that
 * adds it where the caret is.
 */
export function MessageBox({
  value,
  words,
  disabled,
  onChange,
}: {
  value: string;
  words: readonly Word[];
  disabled: boolean;
  onChange: (value: string) => void;
}) {
  const box = useRef<HTMLDivElement>(null);
  // Drawn only when it holds another message than the one given, so typing keeps its caret.
  useLayoutEffect(() => {
    const element = box.current;
    if (!element || read(element) === value) return;
    element.replaceChildren(
      ...parts(value, words).map((part) =>
        typeof part === 'string' ? document.createTextNode(part) : chip(part),
      ),
    );
  }, [value, words]);
  /** Puts `node` where the caret is, or at the end, and the caret after it. */
  function place(node: Node) {
    const element = box.current;
    if (!element) return;
    element.focus();
    const selection = getSelection();
    const held = selection?.rangeCount ? selection.getRangeAt(0) : undefined;
    const range = held && element.contains(held.commonAncestorContainer) ? held : new Range();
    if (range !== held) {
      range.selectNodeContents(element);
      range.collapse(false);
    }
    range.deleteContents();
    range.insertNode(node);
    range.setStartAfter(node);
    range.collapse(true);
    selection?.removeAllRanges();
    selection?.addRange(range);
    onChange(read(element));
  }
  return (
    <div className="automations-compose">
      <div
        ref={box}
        className="automations-message"
        role="textbox"
        aria-label="Message"
        contentEditable={!disabled}
        suppressContentEditableWarning
        onInput={(event) => onChange(read(event.currentTarget))}
        onKeyDown={(event) => {
          if (event.key === 'Enter') {
            event.preventDefault();
            place(document.createTextNode('\n'));
          }
        }}
        onPaste={(event) => {
          event.preventDefault();
          const text = event.clipboardData.getData('text/plain').replace(/\r/g, '');
          if (text) place(document.createTextNode(text));
        }}
      />
      {!disabled && (
        <div className="automations-words">
          {words.map((word) => (
            <button
              key={word.id}
              type="button"
              className="automations-chip"
              onMouseDown={(event) => event.preventDefault()}
              onClick={() => place(chip(word))}
            >
              <Plus size={14} />
              {word.label}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

/** A message as written, read only: its words as chips among the text. */
export function Message({ value, words }: { value: string; words: readonly Word[] }) {
  return (
    <>
      {parts(value, words).map((part, index) =>
        typeof part === 'string' ? (
          part
        ) : (
          <span key={index} className="automations-word">
            {part.label}
          </span>
        ),
      )}
    </>
  );
}
