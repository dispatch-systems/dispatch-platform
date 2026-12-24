import { useRef } from 'react';
import {
  ExternalLink,
  FileUp,
  FolderUp,
  HardDriveDownload,
  Link2,
  Plus,
  Upload,
} from 'lucide-react';
import { Popover } from '../../../../core/shell/frontend/ui/index.js';
import type { useFromDrive } from '../FromDrive.js';
import { Tile } from '../items.js';
import { picked, type Picked } from '../Uploads.js';
import { NEW, type Asked } from './browsing.js';

/**
 * The page's heading: the folder open at Google, at `url`, and its Upload and New menus. Files
 * picked are `offer`ed; `fromDrive` is there when files can come from Google Drive.
 */
export function Heading({
  url,
  fromDrive,
  ask,
  offer,
}: {
  url: string;
  fromDrive?: Pick<ReturnType<typeof useFromDrive>, 'askLink' | 'open'>;
  ask: (asked: Asked) => void;
  offer: (files: Picked[]) => void;
}) {
  const files = useRef<HTMLInputElement>(null);
  const folders = useRef<HTMLInputElement>(null);
  return (
    <div className="page-heading documents-heading">
      <div>
        <h1>Documents</h1>
      </div>
      <div className="heading-actions">
        <a
          className="link-button documents-link-button"
          href={url}
          target="_blank"
          rel="noreferrer"
        >
          <ExternalLink size={16} />
          Open in Drive
        </a>
        <Popover
          className="row-menu documents-upload"
          triggerClassName="link-button documents-link-button"
          label="Upload"
          trigger={
            <>
              <Upload size={16} />
              Upload
            </>
          }
          anchored
        >
          <button onClick={() => files.current?.click()}>
            <span className="documents-menu-icon">
              <FileUp size={16} />
            </span>
            Files
          </button>
          <button onClick={() => folders.current?.click()}>
            <span className="documents-menu-icon">
              <FolderUp size={16} />
            </span>
            Folder
          </button>
          {fromDrive && (
            <>
              <span className="documents-menu-rule" role="separator" />
              <button onClick={fromDrive.askLink}>
                <span className="documents-menu-icon">
                  <Link2 size={16} />
                </span>
                Drive link
              </button>
              <button onClick={fromDrive.open}>
                <span className="documents-menu-icon">
                  <HardDriveDownload size={16} />
                </span>
                Google Drive
              </button>
            </>
          )}
        </Popover>
        <Popover
          className="row-menu documents-new"
          label="New"
          trigger={
            <>
              <Plus size={16} />
              New
            </>
          }
          anchored
        >
          {NEW.map(([kind, label]) => (
            <button key={kind} onClick={() => ask({ to: 'make', kind })}>
              <Tile kind={kind} />
              {label}
            </button>
          ))}
        </Popover>
        <input
          ref={files}
          type="file"
          multiple
          hidden
          aria-label="Files to upload"
          onChange={(event) => {
            offer(picked(event.target.files));
            event.target.value = '';
          }}
        />
        <input
          ref={(input) => {
            folders.current = input;
            if (input) input.webkitdirectory = true;
          }}
          type="file"
          hidden
          aria-label="Folder to upload"
          onChange={(event) => {
            offer(picked(event.target.files));
            event.target.value = '';
          }}
        />
      </div>
    </div>
  );
}
