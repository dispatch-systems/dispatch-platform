import { useState, useEffect } from 'react';
import { ChevronLeft, ImagePlus, PenLine, Pencil, Printer, Send, Trash2 } from 'lucide-react';
import { ConfirmDialog, DataState, ErrorBox } from '../../../../core/shell/frontend/ui/index.js';
import { useAction } from '../../../../core/shell/frontend/runtime/useAction.js';
import type { ConductOverview, ConductWriteup } from '../../api/index.js';
import { deleteWriteup, readWriteup, useWriteup, useDelivery } from '../../api/client.js';
import { NoticePaper } from '../notice/NoticePaper.js';
import { SignedCopy } from './SignedCopy.js';
import { usePrintNotice } from '../notice/usePrintNotice.js';
import { MarkedBy, SignedState, categoryName, personOf } from '../parts.js';
import { DeliveryPanel } from '../electronic/DeliveryPanel.js';
import { PhotoDialog } from './PhotoDialog.js';
import { SignDialog } from './SignDialog.js';
import { WriteupText } from './WriteupText.js';

/**
 * One writeup as it prints: printed, changed or deleted until it's signed, then only printed,
 * or its photo replaced or the writeup deleted by someone who manages Conduct (`manages`). On a
 * phone its words are text above the page, its photo, Print and Mark signed stay at the foot of
 * the screen, and Delete ends the page.
 */
export function WriteupView({
  overview,
  id,
  manages,
  timezone,
  sendOnOpen,
  openedSend,
  back,
  edit,
  take,
}: {
  overview: ConductOverview;
  id: string;
  manages: boolean;
  timezone: string;
  sendOnOpen?: number;
  openedSend: () => void;
  back: () => void;
  edit: () => void;
  take: (overview?: ConductOverview) => void;
}) {
  const read = useWriteup(id);
  const delivery = useDelivery(id);
  const [sending, setSending] = useState(sendOnOpen);
  useEffect(() => {
    if (sendOnOpen !== undefined) openedSend();
  }, [openedSend, sendOnOpen]);
  const { print, sheet, error: printError } = usePrintNotice();
  const [signing, setSigning] = useState<ConductWriteup>();
  const beginSign = useAction(async () => {
    const fresh = await readWriteup(id);
    if (!fresh.signedOn && !fresh.electronic) setSigning(fresh);
  });
  const [photographing, setPhotographing] = useState<ConductWriteup>();
  const beginPhoto = useAction(async () => setPhotographing(await readWriteup(id)));
  const [deleting, setDeleting] = useState(false);
  const remove = useAction(
    async (revision: number) => {
      take(await deleteWriteup(id, revision));
      back();
    },
    { success: 'Writeup deleted' },
  );
  return (
    <>
      <button type="button" className="conduct-back" onClick={back}>
        <ChevronLeft size={15} />
        Conduct
      </button>
      <ErrorBox message={printError} />
      <DataState data={read.data} error={read.error} retry={read.refresh}>
        {(writeup) => {
          const person = personOf(overview, writeup.person);
          return (
            <div className="conduct-writeup">
              <div className="page-heading">
                <div>
                  <h1>{person.name}</h1>
                  <p className="conduct-subtitle">
                    {categoryName(overview, writeup.categoryId)} <SignedState writeup={writeup} />
                    <MarkedBy overview={overview} writeup={writeup} />
                  </p>
                </div>
                <div className="heading-actions">
                  {((!writeup.signedOn && !writeup.electronic) || manages) && (
                    <button
                      type="button"
                      className="danger conduct-writeup-delete"
                      onClick={() => setDeleting(true)}
                    >
                      <Trash2 size={16} />
                      Delete
                    </button>
                  )}
                  {!writeup.signedOn && !writeup.electronic && (
                    <button type="button" onClick={edit}>
                      <Pencil size={16} />
                      Edit
                    </button>
                  )}
                  <div className="conduct-actions-main">
                    {writeup.signedOn && !writeup.electronic && manages && (
                      <button
                        type="button"
                        disabled={beginPhoto.busy}
                        onClick={() => void beginPhoto.run()}
                      >
                        <ImagePlus size={16} />
                        {writeup.hasCopy ? 'Replace photo' : 'Add photo'}
                      </button>
                    )}
                    {(!writeup.signedOn || writeup.electronic) && !delivery.data?.active && (
                      <button type="button" onClick={() => setSending(writeup.revision)}>
                        <Send size={16} />
                        {writeup.electronic ? 'Send copy' : 'Send'}
                      </button>
                    )}
                    <button type="button" onClick={() => print(writeup)}>
                      <Printer size={16} />
                      Print
                    </button>
                    {!writeup.signedOn && !writeup.electronic && (
                      <button
                        type="button"
                        className="primary"
                        disabled={beginSign.busy}
                        onClick={() => void beginSign.run()}
                      >
                        <PenLine size={16} />
                        Mark signed
                      </button>
                    )}
                  </div>
                </div>
              </div>
              <DeliveryPanel
                key={writeup.revision}
                writeup={writeup}
                timezone={timezone}
                read={delivery}
                sending={sending === writeup.revision}
                close={() => setSending(undefined)}
                refresh={read.refresh}
              />
              <WriteupText writeup={writeup} />
              <NoticePaper content={writeup} />
              {writeup.hasCopy && !writeup.electronic && (
                <section className="conduct-copy-section">
                  <h2 className="conduct-section-title">Signed copy</h2>
                  <SignedCopy id={writeup.id} revision={writeup.revision} />
                </section>
              )}
              {signing && (
                <SignDialog
                  overview={overview}
                  writeup={signing}
                  close={() => setSigning(undefined)}
                  signed={() => {
                    take();
                    setSigning(undefined);
                  }}
                />
              )}
              {photographing && (
                <PhotoDialog
                  writeup={photographing}
                  close={() => setPhotographing(undefined)}
                  kept={() => {
                    take();
                    setPhotographing(undefined);
                  }}
                />
              )}
              {deleting && (
                <ConfirmDialog
                  title="Delete writeup"
                  confirm="Delete"
                  tone="danger"
                  busy={remove.busy}
                  onCancel={() => setDeleting(false)}
                  onConfirm={() => void remove.run(writeup.revision)}
                >
                  This writeup for {person.name} will be deleted.
                </ConfirmDialog>
              )}
            </div>
          );
        }}
      </DataState>
      {sheet}
    </>
  );
}
