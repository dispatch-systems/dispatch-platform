import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
  type ReactNode,
} from 'react';
import { X } from 'lucide-react';
import { messageOf } from '../lib/errors.js';
import { ErrorBox } from '../ui/ErrorBox.js';

/** A button a toast offers beside its notice, such as Undo: pressing it closes the toast. */
type ToastAction = { label: string; run: () => void };
/** What a page does with feedback. It stays the same as toasts and errors come and go, so
 * showing one draws only where it shows. */
type Feedback = {
  /** Runs `work`, then toasts `success` or shows why it failed at the top of the page. */
  perform: (work: () => Promise<unknown>, success?: string) => Promise<boolean>;
  notify: (notice: string, action?: ToastAction) => void;
  fail: (error: string) => void;
};
/** What shows now. */
type Shown = { error: string; notice: string; action?: ToastAction };
const Context = createContext<Feedback | null>(null);
const ShownContext = createContext<Shown>({ error: '', notice: '' });

export function FeedbackProvider({ children }: { children: ReactNode }) {
  const [toast, setToast] = useState<{ notice: string; action?: ToastAction }>({ notice: '' }),
    [error, fail] = useState('');
  const notify = useCallback<Feedback['notify']>(
    (notice, action) => setToast({ notice, action }),
    [],
  );
  const { notice, action } = toast;
  // One with an action stays a little longer, to be pressed.
  useEffect(() => {
    if (!notice) return;
    const timer = setTimeout(() => notify(''), action ? 8000 : 5000);
    return () => clearTimeout(timer);
  }, [toast, notice, action, notify]);
  const perform = useCallback<Feedback['perform']>(
    async (work, success) => {
      fail('');
      try {
        await work();
        if (success) notify(success);
        return true;
      } catch (error) {
        fail(messageOf(error));
        return false;
      }
    },
    [notify],
  );
  const feedback = useMemo(() => ({ perform, notify, fail }), [perform, notify]);
  const shown = useMemo(() => ({ error, notice, action }), [error, notice, action]);
  return (
    <Context value={feedback}>
      <ShownContext value={shown}>{children}</ShownContext>
    </Context>
  );
}

export function useFeedback() {
  const feedback = useContext(Context);
  if (!feedback) throw new Error('useFeedback needs a FeedbackProvider');
  return feedback;
}

/** Where the page shows the app-level error and toast. */
export function FeedbackMessages() {
  const { notify } = useFeedback();
  const { error, notice, action } = useContext(ShownContext);
  return (
    <>
      <ErrorBox message={error} />
      {notice && (
        <div className="toast" role="status">
          {notice}
          {action && (
            <button
              className="toast-action"
              onClick={() => {
                notify('');
                action.run();
              }}
            >
              {action.label}
            </button>
          )}
          <button aria-label="Dismiss notification" onClick={() => notify('')}>
            <X size={16} />
          </button>
        </div>
      )}
    </>
  );
}
