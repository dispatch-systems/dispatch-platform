import { Component, useEffect, useState, type ReactNode } from 'react';
import { reloadIfNewer } from '../runtime/browser-update.js';
import { Loading } from './Loading.js';

/** Still loading while it asks for a newer build, which reloads the page; without one, the error. */
function PageFailed() {
  const [asking, setAsking] = useState(true);
  useEffect(() => {
    const left = new AbortController();
    void reloadIfNewer(left.signal).then((reloading) => {
      if (!left.signal.aborted) setAsking(reloading);
    });
    return () => left.abort();
  }, []);
  if (asking) return <Loading />;
  return (
    <section role="alert">
      <p>This page could not load. Check your connection and try again.</p>
      <button onClick={() => location.reload()}>Reload page</button>
    </section>
  );
}

/** A failed route download leaves a recoverable screen instead of a blank dashboard. */
export class PageBoundary extends Component<
  { children: ReactNode; resetKey?: string },
  { failed: boolean }
> {
  state = { failed: false };
  static getDerivedStateFromError() {
    return { failed: true };
  }
  componentDidUpdate(previous: Readonly<{ children: ReactNode; resetKey?: string }>) {
    if (this.state.failed && previous.resetKey !== this.props.resetKey)
      this.setState({ failed: false });
  }
  render() {
    return this.state.failed ? <PageFailed /> : this.props.children;
  }
}
