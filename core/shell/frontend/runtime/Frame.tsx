import { useEffect, useRef, useState } from 'react';
import { view } from './api.js';
import { frameEnvelope, frameTheme, type FrameEnvelope } from './frames.js';

/**
 * One of a feature's frames, as its route serves it at `path`: a page of its own under rules
 * of its own, in the dashboard's theme. `heard` is given what the frame says and how to
 * answer it.
 */
export function Frame({
  path,
  title,
  className,
  focused,
  inert,
  heard,
}: {
  path: string;
  title: string;
  className?: string;
  /** Takes the keyboard once it has loaded, as a game does, and again each time this turns on. */
  focused?: boolean;
  /** Takes neither presses nor the keyboard, as while a menu of the page's is open over it. */
  inert?: boolean;
  heard?: (message: unknown, answer: (message: unknown) => void) => void;
}) {
  const frame = useRef<HTMLIFrameElement>(null);
  const [loaded, setLoaded] = useState(false);
  useEffect(() => {
    if (focused && loaded) frame.current?.focus();
  }, [focused, loaded]);
  // Its address names the view and the theme it opened in; a later theme reaches it below.
  const [src] = useState(() => `${path}?${new URLSearchParams({ view, theme: frameTheme() })}`);
  const latest = useRef(heard);
  useEffect(() => {
    latest.current = heard;
  }, [heard]);
  useEffect(() => {
    const say = (said: FrameEnvelope) =>
      frame.current?.contentWindow?.postMessage(said, location.origin);
    const listen = (event: MessageEvent) => {
      const said = frameEnvelope(event, frame.current?.contentWindow);
      if (said && 'message' in said)
        latest.current?.(said.message, (message) => say({ dispatchFrame: 1, message }));
    };
    window.addEventListener('message', listen);
    const theme = new MutationObserver(() => say({ dispatchFrame: 1, theme: frameTheme() }));
    theme.observe(document.documentElement, { attributeFilter: ['data-theme'] });
    return () => {
      window.removeEventListener('message', listen);
      theme.disconnect();
    };
  }, []);
  return (
    <iframe
      ref={frame}
      className={className}
      title={title}
      src={src}
      inert={inert}
      onLoad={() => setLoaded(true)}
    />
  );
}
