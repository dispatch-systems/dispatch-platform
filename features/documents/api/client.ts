import { useMemo } from 'react';
import { ApiError, wordedApi } from '../../../core/shell/frontend/runtime/api.js';
import { useData } from '../../../core/shell/frontend/runtime/data-reads.js';
import { dataCache } from '../../../core/shell/frontend/runtime/data-cache.js';
import { canPrefetch } from '../../../core/shell/frontend/runtime/prefetch.js';
import { download, upload } from '../../../core/shell/frontend/runtime/transfer.js';
import type { DocumentsAccount } from './generated/DocumentsAccount.js';
import type { DocumentsOverview } from './generated/DocumentsOverview.js';
import type { GoogleConnected } from './generated/GoogleConnected.js';
import type { GoogleSignIn } from './generated/GoogleSignIn.js';
import type { DocumentsFolder } from './generated/DocumentsFolder.js';
import type { DocumentsFolderRead } from './generated/DocumentsFolderRead.js';
import type { DocumentsItem } from './generated/DocumentsItem.js';
import type { NewKind } from './generated/NewKind.js';
import type { MySharing } from './generated/MySharing.js';
import type { AddedFiles } from './generated/AddedFiles.js';
import type { MovedItem } from './generated/MovedItem.js';

export type { DocumentsAccount } from './generated/DocumentsAccount.js';
export type { DriveStorage } from './generated/DriveStorage.js';
export type { DocumentsOverview } from './generated/DocumentsOverview.js';
export type { DocumentsConnection } from './generated/DocumentsConnection.js';
export type { DocumentsFolder } from './generated/DocumentsFolder.js';
export type { DocumentsFolderRead } from './generated/DocumentsFolderRead.js';
export type { FolderStep } from './generated/FolderStep.js';
export type { DocumentsItem } from './generated/DocumentsItem.js';
export type { ItemKind } from './generated/ItemKind.js';
export type { NewKind } from './generated/NewKind.js';
export type { MySharing } from './generated/MySharing.js';
export type { PickerSetup } from './generated/PickerSetup.js';
export type { AddedFiles } from './generated/AddedFiles.js';
export type { MovedItem } from './generated/MovedItem.js';

// Documents's endpoints, as its screens call them.

/**
 * What its error codes say. Only its page and its cards on Settings' Connections make the calls
 * that raise them, so they load with those.
 */
const wording: Record<string, string> = {
  google_unavailable: "Google isn't set up for Dispatch yet. Ask Dispatch support to finish it.",
  google_unreachable: "Google didn't answer. Try again in a minute.",
  google_sign_in_failed: "Google didn't finish signing in. Try connecting again.",
  google_drive_not_allowed:
    'Google wasn’t given access to Drive. Connect again, and leave the Drive box checked on Google’s screen.',
  google_email_unverified:
    "That Google account's email address isn't verified. Verify it with Google, or use another account.",
  documents_connect_expired: 'That sign-in took too long or was already used. Connect again.',
  documents_account_mismatch:
    'Reconnect with the Google account Documents was set up with. To use a different account, disconnect Google first.',
  google_connection_broken: 'Google stopped accepting the connection. Reconnect Google.',
  documents_not_connected: "Documents isn't connected to Google. Refresh the page.",
  documents_item_not_found:
    'That file or folder is gone: someone moved it, trashed it or changed it in Google Drive. Refresh the page.',
  documents_name_invalid: 'Choose a name of up to 200 characters.',
  documents_extension_kept: "A file's extension stays as it is when it's renamed.",
  documents_storage_full:
    'The Google account that holds Documents is out of storage. Free up space in it, or add storage with Google One.',
  documents_too_many_files: 'Documents holds more files than Dispatch can list at once.',
  documents_cannot_move: 'Only its owner can move this file. They can move it in Google Drive.',
  documents_move_inside: "A folder can't go inside itself.",
  documents_picked_elsewhere:
    "The Google account that holds Documents can't open that file. Ask its owner to share it with you, then add it again.",
  upload_too_large: 'Files can be up to 100 MB.',
  uploads_busy: 'Dispatch is busy with other uploads. Try again in a minute.',
  upload_incomplete: "The file didn't finish uploading. Try again.",
  documents_not_downloadable: "Google doesn't let this kind of file be downloaded.",
  documents_export_too_large:
    'Google downloads Docs, Sheets and Slides as Office files only up to 10 MB. Open it in Google instead.',
};
const call = wordedApi(wording);
/** A file's move to or from the server, its failure worded as the calls' are. */
async function moving<T>(work: Promise<T>) {
  try {
    return await work;
  } catch (error) {
    const worded = error instanceof ApiError && wording[error.code];
    throw worded ? new ApiError(error.code, worded, error.status, error.requestId) : error;
  }
}

/** The DSP's Google connection, and whether it can make one: kept, as the page's opening reads it. */
export const useDocumentsOverview = () =>
  useData<DocumentsOverview>('/api/dsp/documents', 0, undefined, undefined, true);
/** The DSP's Google account, as those who manage its connections see it. */
const documentsAccountUrl = '/api/dsp/documents/account';
// A reader stays the same function from one render to the next: a new one reads again.
const readAccount = (signal: AbortSignal) =>
  call<DocumentsAccount>(documentsAccountUrl, undefined, signal);
export const useDocumentsAccount = () =>
  useData<DocumentsAccount>(documentsAccountUrl, 0, undefined, undefined, false, readAccount);
/** Starts a sign-in with Google to connect the DSP's account: where the browser goes next. */
export const connectGoogle = () => call<GoogleSignIn>('/api/dsp/documents/connect', {});
/** Finishes the sign-in Google sent the browser back from. */
export const finishGoogle = (state: string, code: string) =>
  call<GoogleConnected>('/api/dsp/documents/connect/finish', { state, code });
export const disconnectGoogle = () => call<DocumentsAccount>('/api/dsp/documents/disconnect', {});

/** What a folder holds, or with `query`, what a search inside it found. No folder: the top. */
export const documentsFolderUrl = (folder?: string, query?: string) => {
  const params = new URLSearchParams();
  if (folder) params.set('id', folder);
  if (query?.trim()) params.set('q', query.trim());
  const search = params.toString();
  return `/api/dsp/documents/folder${search ? `?${search}` : ''}`;
};
/** How often the folder open is asked for again, for what changed in Google Drive. */
const FOLLOW_MS = 15_000;
let moments = 0;
/**
 * A moment of the page's, after every one before: when it asked for a folder, or Google confirmed
 * a change. A clock can't say which came first, as it can stand still or be set back.
 */
export const moment = () => ++moments;
/**
 * A folder as read, and the moment the page asked for it: a reading Google answers as it did the
 * last is still a new one, which a change Google confirmed before it was asked for waits on
 * (`usePending`). Legacy cached folders may have neither a revision nor a moment.
 */
export type FolderReading = DocumentsFolder & { revision?: string; asked?: number };
/** The transport route, while the legacy URL remains the single logical cache key. */
const folderReadUrl = (url: string, since?: string) => {
  const [path, query] = url.split('?');
  const params = new URLSearchParams(query);
  if (since) params.set('since', since);
  const search = params.toString();
  return `${path}/read${search ? `?${search}` : ''}`;
};
/** Reads the folder or search `url` names, against this request's captured complete baseline. */
export function readFolder(
  url: string,
  priority: 'auto' | 'high' | 'low' = 'auto',
  mode: 'once' | 'mounted' = 'once',
) {
  // A large listing can exceed the shared cache budget. Borrow only what this view
  // still holds, without keeping its files alive after it moves on.
  let last: { session: number; generation: number; reading: WeakRef<FolderReading> } | undefined;
  return async (signal: AbortSignal): Promise<FolderReading> => {
    signal.throwIfAborted();
    const session = dataCache.session;
    const { data, generation } = dataCache.peek(url);
    const baseline =
      (data as FolderReading | undefined) ??
      (last?.session === session && last.generation === generation
        ? last.reading.deref()
        : undefined);
    const since = baseline?.revision;
    const asked = moment();
    const answer = await call<DocumentsFolderRead>(
      folderReadUrl(url, since),
      undefined,
      signal,
      priority,
    );
    signal.throwIfAborted();
    if (dataCache.session !== session || dataCache.peek(url).generation !== generation)
      throw new DOMException('Aborted', 'AbortError');
    const folder =
      answer.folder === null ? (since === answer.revision ? baseline : undefined) : answer.folder;
    if (!folder || !/^[a-f0-9]{64}$/.test(answer.revision))
      throw new ApiError(
        'invalid_api_response',
        'The server returned an unexpected response. Refresh and try again.',
        502,
      );
    // A new reading must reach usePending even when all content is unchanged.
    const reading = {
      ...folder,
      grantGeneration: answer.grantGeneration,
      revision: answer.revision,
      asked,
    };
    if (mode === 'mounted') last = { session, generation, reading: new WeakRef(reading) };
    return reading;
  };
}
/** A folder, kept once read: it shows at once when it opens again, and is asked for anew. */
export function useDocumentsFolder(folder?: string, query?: string) {
  const url = documentsFolderUrl(folder, query);
  const read = useMemo(() => readFolder(url, 'auto', 'mounted'), [url]);
  return useData<FolderReading>(url, FOLLOW_MS, undefined, undefined, true, read);
}
/** Reads a folder ahead of its opening, as the pointer rests on it. */
export function prefetchFolder(folder?: string) {
  if (!canPrefetch()) return;
  const url = documentsFolderUrl(folder);
  void dataCache.read(url, readFolder(url)).catch(() => {});
}
/** Has every folder read since anything changed read again, as a finished upload does. */
export const foldersChanged = () =>
  dataCache.invalidate((url) => url.startsWith('/api/dsp/documents/folder'));
/** Captured by the action's preparer. Never read a mutable latest-generation global here. */
const precondition = (grantGeneration?: string) =>
  grantGeneration === undefined ? {} : { grantGeneration };
/** Makes a folder, Doc, Sheet or Slides in `folder`, or at the top. */
export const createItem = (
  folder: string | undefined,
  kind: NewKind,
  name: string,
  grantGeneration?: string,
) =>
  call<DocumentsItem>('/api/dsp/documents/new', {
    folder: folder ?? null,
    kind,
    name,
    ...precondition(grantGeneration),
  });
/** The most one upload takes: 100 MB. */
export const UPLOAD_LIMIT = 100 * 1024 * 1024;
/** Uploads `file` named `name` into `folder`, or the top, telling `progress` how much went. */
export const uploadFile = (
  file: File,
  name: string,
  folder: string | undefined,
  progress?: (sent: number) => void,
  signal?: AbortSignal,
  grantGeneration?: string,
) => {
  const params = new URLSearchParams({ name });
  if (grantGeneration !== undefined) params.set('grantGeneration', grantGeneration);
  if (folder) params.set('folder', folder);
  if (file.type) params.set('type', file.type);
  return moving(
    upload<DocumentsItem>(`/api/dsp/documents/upload?${params}`, file, progress, signal),
  );
};
/** Adds files picked with Google's picker to `folder`, or the top. */
export const addFiles = (files: string[], folder: string | undefined, grantGeneration?: string) =>
  call<AddedFiles>('/api/dsp/documents/add', {
    files,
    folder: folder ?? null,
    ...precondition(grantGeneration),
  });
/**
 * The address of Google's picture of a file, from the one its item names, as large as the screen
 * shows it sharply: 600 pixels on a high-density screen, 300 on an ordinary one, which holds a
 * quarter of the memory once shown.
 */
export const thumbnailUrl = (url: string) =>
  `${url}&s=${window.devicePixelRatio > 1.25 ? 600 : 300}`;
/** Saves the file `id`: Google's own Docs, Sheets and Slides as Word, Excel and PowerPoint. */
export const downloadItem = (id: string) =>
  moving(download(`/api/dsp/documents/items/${encodeURIComponent(id)}/download`));
export const renameItem = (id: string, name: string, grantGeneration?: string) =>
  call<DocumentsItem>(`/api/dsp/documents/items/${encodeURIComponent(id)}/rename`, {
    name,
    ...precondition(grantGeneration),
  });
/** Moves a file or folder, with whatever it holds, into `folder`, or the top. */
export const moveItem = (id: string, folder: string | undefined, grantGeneration?: string) =>
  call<MovedItem>(`/api/dsp/documents/items/${encodeURIComponent(id)}/move`, {
    folder: folder ?? null,
    ...precondition(grantGeneration),
  });
/** Moves a file or folder, with whatever it holds, to the Google account's trash. */
export const trashItem = (id: string, grantGeneration?: string) =>
  call<unknown>(
    `/api/dsp/documents/items/${encodeURIComponent(id)}/trash`,
    precondition(grantGeneration),
  );

/**
 * Starts the sign-in that links the member's own Google account: where the browser goes. Google
 * sends them back to Settings' Connections when they started there, or else to Documents.
 */
export const linkGoogle = (from?: 'settings') =>
  call<GoogleSignIn>('/api/dsp/documents/link', from ? { from } : {});
/** Finishes it, once Google sent the browser back. */
export const finishLink = (state: string, code: string) =>
  call<MySharing | null>('/api/dsp/documents/link/finish', { state, code });
