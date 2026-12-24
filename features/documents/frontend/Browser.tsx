import { useEffect, useState } from 'react';
import { useSettled } from '../../../core/shell/frontend/runtime/useSettled.js';
import { LayoutGrid, List, Upload } from 'lucide-react';
import type { DspView } from '../../../core/accounts/api/index.js';
import {
  DataState,
  Empty,
  SearchInput,
  useKeptView,
  ViewSwitch,
  type ViewOption,
} from '../../../core/shell/frontend/ui/index.js';
import {
  foldersChanged,
  useDocumentsFolder,
  type DocumentsConnection,
  type DocumentsOverview,
} from '../api/client.js';
import { UploadNaming, UploadsPanel, dropped, useUploads, type Picked } from './Uploads.js';
import { useFromDrive } from './FromDrive.js';
import {
  FILTERS,
  LAYOUT,
  overlaid,
  shown,
  useFolder,
  type Asked,
  type Filter,
  type Layout,
} from './browser/browsing.js';
import { Dialogs } from './browser/dialogs.js';
import { Heading } from './browser/Heading.js';
import { useDragging } from './browser/useDragging.js';
import { useItemChanges } from './browser/useItemChanges.js';
import { useListing } from './browser/useListing.js';
import { usePending } from './browser/usePending.js';
import { useSelection } from './browser/useSelection.js';
import { Listing, Path, type Moves } from './browser/views.js';

/** The ways a folder shows, beside its search. */
const LAYOUTS: readonly ViewOption<Layout>[] = [
  { value: 'list', label: 'List', icon: List },
  { value: 'grid', label: 'Grid', icon: LayoutGrid },
];

// Composes folder reads, optimistic changes, selection, dragging and the browser's views/dialogs.

export function Browser({
  view,
  overview,
  connection,
  overviewChanged,
}: {
  view: DspView;
  overview: DocumentsOverview;
  connection: DocumentsConnection;
  overviewChanged: () => void;
}) {
  const folder = useFolder();
  const [search, setSearch] = useState('');
  const query = useSettled(search);
  const [filter, setFilter] = useState<Filter>('all');
  const [layout, choose] = useKeptView(LAYOUT, LAYOUTS, 'grid');
  const listing = useDocumentsFolder(folder, query);
  const [asked, ask] = useState<Asked>();
  const searching = Boolean(query.trim());
  const read = listing.data;
  const changes = usePending(folder, read, searching);
  const uploads = useUploads(folder, (item, into) => {
    changes.settle(changes.show({ folder: into, change: 'made', item }), item);
    foldersChanged();
  });
  // Files picked or dropped on their own are named before they go up; a folder goes as it is.
  // They go into the folder open, or the folder they were dropped on.
  const [naming, setNaming] = useState<{ files: Picked[]; into?: string }>();
  const offer = (files: Picked[], into = folder) => {
    if (files.some((each) => !each.path.length)) setNaming({ files, into });
    else void uploads.start(files, into);
  };
  const fromDrive = useFromDrive(overview.picker, folder, () => {
    listing.refresh();
    overviewChanged();
  });
  // A listing Google refused may mean the connection broke: the overview says.
  useEffect(() => {
    if (listing.error) overviewChanged();
  }, [listing.error, overviewChanged]);
  useEffect(() => setSearch(''), [folder]);
  const { at, coming, path, name, showsSearch } = useListing(folder, searching, listing);
  const top = !folder;
  const items = at
    ? overlaid(at.items, changes.pending, folder, showsSearch).filter(shown(filter))
    : [];
  const selection = useSelection(items, [folder, query, filter]);
  const itemChanges = useItemChanges(folder, changes, selection.clear);
  const dragging = useDragging({ chosen: selection.chosen, move: itemChanges.move, offer });
  const moves: Moves = {
    selected: selection.selected,
    carrying: dragging.carrying,
    over: dragging.over,
    pick: selection.pick,
    drag: dragging.drag,
    dragEnd: dragging.dragEnd,
    takes: dragging.takes,
    moveTo: (item) => ask({ to: 'move', items: selection.chosen(item) }),
  };
  // Where files from the computer go: the folder under the pointer, or the folder open.
  const over = dragging.over;
  const overName =
    over === undefined
      ? undefined
      : over
        ? (items.find((item) => item.id === over)?.name ??
          path.find((step) => step.id === over)?.name)
        : 'Documents';
  return (
    <>
      <Heading
        url={read?.url ?? connection.folderUrl}
        fromDrive={overview.picker ? fromDrive : undefined}
        ask={ask}
        offer={offer}
      />
      <div className="documents-toolbar">
        {path.length > 0 ? (
          <Path view={view} path={path} moves={moves} />
        ) : (
          <div className="documents-pills" role="group" aria-label="Show">
            {FILTERS.map(([value, label]) => (
              <button key={value} aria-pressed={filter === value} onClick={() => setFilter(value)}>
                {label}
              </button>
            ))}
          </div>
        )}
        <div>
          <SearchInput
            type="search"
            label={top ? 'Search Documents' : 'Search this folder'}
            placeholder={top ? 'Search Documents' : 'Search this folder'}
            value={search}
            onChange={setSearch}
          />
          <ViewSwitch value={layout} options={LAYOUTS} onChange={choose} />
        </div>
      </div>
      <div
        className={`documents-drop${dragging.filesOver ? ' dragging' : ''}`}
        onDragOver={(event) => {
          if (dragging.carries() || !event.dataTransfer.types.includes('Files')) return;
          event.preventDefault();
          dragging.setFilesOver(true);
        }}
        onDragLeave={(event) => {
          if (!event.currentTarget.contains(event.relatedTarget as Node | null))
            dragging.setFilesOver(false);
        }}
        onDrop={(event) => {
          if (dragging.carries() || !event.dataTransfer.types.includes('Files')) return;
          event.preventDefault();
          dragging.setFilesOver(false);
          void dropped(event.dataTransfer).then((files) => offer(files));
        }}
        onClick={(event) => {
          // A click beside everything lets go of the selection.
          if (selection.selected.size && !(event.target as Element).closest('[data-item]'))
            selection.clear();
        }}
      >
        {dragging.filesOver && (
          <div className="documents-drop-hint" aria-hidden>
            <span>
              <Upload size={18} />
              Drop to upload to {overName ?? (path.length ? name : 'Documents')}
            </span>
          </div>
        )}
        {coming && <div className="documents-progress" role="status" aria-label="Loading" />}
        <DataState data={at} error={listing.error} retry={listing.refresh}>
          {(at) => {
            if (!items.length)
              return showsSearch ? (
                <Empty title="Nothing found">
                  No file or folder {top ? 'in Documents' : `in ${name}`} has that in its name.
                </Empty>
              ) : at.items.length ? (
                <Empty title={`No ${FILTERS.find(([value]) => value === filter)![1]} here`} />
              ) : (
                <Empty title={top ? 'Nothing here yet' : `${name} is empty`}>
                  Use New to add a folder, a Google Doc, a Sheet or Slides, or drop files here to
                  upload them.
                </Empty>
              );
            return (
              <div className={coming ? 'documents-coming' : undefined}>
                <Listing
                  key={`${folder}:${query}:${filter}`}
                  view={view}
                  items={items}
                  searching={showsSearch}
                  ask={ask}
                  moves={moves}
                  layout={layout}
                  reveal={changes.reveal}
                  revealed={changes.revealed}
                />
              </div>
            );
          }}
        </DataState>
      </div>
      <UploadsPanel uploads={uploads.uploads} clear={uploads.clear} />
      {naming && (
        <UploadNaming
          files={naming.files}
          upload={(files) => void uploads.start(files, naming.into)}
          done={() => setNaming(undefined)}
        />
      )}
      {fromDrive.dialog}
      <Dialogs
        asked={asked}
        done={() => ask(undefined)}
        path={path}
        from={showsSearch ? undefined : (folder ?? null)}
        changes={itemChanges}
      />
    </>
  );
}
