import { useLayoutEffect, useRef, type ReactNode } from 'react';
import '../../../../../core/shell/frontend/ui/modal.css';

// The game runs in its own frame. A native dialog keeps focus and the backdrop
// inside it without bringing the dashboard's modal runtime into the game bundle.
export function Dialog({
  title,
  onClose,
  dismissible = true,
  children,
}: {
  title: string;
  onClose: () => void;
  dismissible?: boolean;
  children: ReactNode;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  useLayoutEffect(() => {
    const dialog = ref.current!;
    dialog.showModal();
    return () => dialog.close();
  }, []);
  return (
    <dialog
      ref={ref}
      aria-label={title}
      onCancel={(event) => {
        event.preventDefault();
        if (dismissible) onClose();
      }}
      onMouseDown={(event) => {
        if (dismissible && event.target === event.currentTarget) onClose();
      }}
    >
      <div className="modal">
        <div className="modal-heading">
          <h2>{title}</h2>
          {dismissible && (
            <button type="button" aria-label="Close dialog" onClick={onClose}>
              ×
            </button>
          )}
        </div>
        {children}
      </div>
    </dialog>
  );
}
