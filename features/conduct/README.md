# Conduct

A DSP's writeups of its drivers, and where each driver stands. A writeup is a Corrective Action
Notice in a category (Safety, Excessive Tardies, POD, …), at a tier: Verbal, Written or Final, a
final one just that, with a suspension of a length someone types, or pending further
investigation. Each category climbs its tiers on its own, and steps back down in time: after a
set number of days, weeks or months it reduces one tier, or fully resets to a clean record, or
it never does. The wait runs from the driver's latest writeup in the category, and each tier it
reduces by starts the next wait. A driver's next writeup in it is suggested
one tier above where they stand, never below the tier the category starts at, and Final again
once they're at Final; written, it puts them at its tier, or keeps them higher, and starts the
wait again.

Save Only stores the notice. Print saves and opens the paper form. Send saves and opens a
destination picker, also available on saved notices. Cancel leaves the notice saved. Only
confirming a destination queues a message. Paper signatures still need a photo.

Electronic delivery uses a collected email, a matched Slack account or a personal number
from a connected phone the member may use. Hidden and beta phone lines are excluded on
selection and submission. A paired offline phone has ten minutes to take the message.
The message carries both the link and four-digit PIN, so anyone with the message can
respond. Resends keep the same credentials with no deadline. An edit, revocation, replacement,
return to paper, signature or refusal closes the old invitation. Five wrong PINs temporarily
lock it. An employee can comment, draw or type a signature, or confirm a refusal. Either
outcome preserves a PDF and allows a 15-minute download. A member can send a new copy-only
invitation without reopening the decision.

- **Switch:** `conduct`, off for every DSP until the platform owner switches it on. It needs no
  connection.
- **Uses:** `automated_texts` for texts and Slack messages, platform mail for email, and
  `files`, what a feature exposes as where a DSP keeps its files, to back signed
  copies up while the DSP has one and chose to. Conduct never learns which feature keeps them.
- **Permissions:** `conduct.use`, to see every writeup, write one up, change or delete one not yet
  signed, and mark one signed. `conduct.manage`, which includes it, to replace a signed one's
  photo or add one it lacks, to delete a signed one, and to add, change, retire and restore
  categories and how each steps down. Only owners hold them
  until a role grants them.
- **Page:** Conduct, in a DSP's sidebar: Drivers (each driver at a tier, their tier in each
  category) and Writeups (every writeup), a driver's own page (each category's tier and when it
  next steps down), a writeup's, and the form that
  writes or changes one beside its notice. Its search, category, tier and signature filters are in the address (`frontend/address.ts`),
  so Back and links restore them; page cursors and scroll return with the list. The tabs other
  features add to the page follow its own.
- **API** (`api/routes.rs`): `GET /api/dsp/conduct` reads compact categories, people, current standings,
  driver totals and category counts. It uses the shared read cache, evicted by Conduct, DSP
  and directory changes, with the DSP-local date in its key. The page consumes prefetched
  data, revalidates while visible and at the DSP date boundary, and refreshes before starting
  a notice. `GET /api/dsp/conduct/writeups` returns a bounded page filtered by person, search,
  category, tier and signature state, with a cursor naming the complete date/creation/id
  ordering. Merged directory codes are resolved before filtering.
  `GET /api/dsp/conduct/context` supplies standing and previous notices at the selected
  notice date, preserving an edited notice's position within that day. A writeup mutation
  answers with that writeup; deleting one, and category mutations, with the compact overview.
  GET and POST `/api/dsp/conduct/writeups/{id}/electronic` read delivery choices and activity
  and manage the invitation. Employees use the DSP address and `/api/conduct/` endpoints
  `open`, `original`, `respond` and `copy` without a Dispatch account.
  Paper signing needs a photo kept (`conduct_copy_required` without it). Keeping a photo of a signed
  one, through the same `/copy`, and deleting a signed one need `conduct.manage`
  (`permission_denied` without it). Writeups under
  `/api/dsp/conduct/writeups[/{id}[/sign|/delete|/copy]]`, behind `conduct.use`; categories under
  `/api/dsp/conduct/categories[/{id}[/retire|/restore]]`, behind `conduct.manage`, as are the read-only
  `GET /api/dsp/conduct/categories/{id}/impact` preview of a proposed step-down rule,
  bound to the category revision, and `GET /api/dsp/conduct/backup`: where the DSP's files are kept, by the name members know that
  by; whether the backup is failing; why, in the words of what keeps them: why it can't keep
  them now, or why it didn't keep the copy tried latest; and how many signed copies aren't
  backed up yet. It answers only a member who may still read it once those are asked.
- **Data**, in each DSP's own database:
  - `conduct_categories`: each category's name, starting tier, step down (reduce or reset, and
    after how long, or none) and the wording of the three sections a new writeup starts with,
    `[…]` marking a blank. Every DSP starts with twelve (`migrations/dsp/0001_conduct.sql`), each
    starting at Verbal and reducing a tier every six months. A retired one stays for its
    writeups. Where everyone stands is worked out on every read, so a changed step down applies
    to everyone at once; writeups stay as they were written.
  - `conduct_writeups`: each writeup as it prints. Migration 6 records whether the form added the
    investigation sentence so an edit can remove it without deleting identical text someone typed.
    Existing writeups keep their wording. Each writeup names its person by their code in core's
    directory (`people::everyone`) and keeps their name as printed; the page shows whoever the
    code names now, a merged person's code finding whoever kept their IDs. Signed, it never
    changes again, and only a member who manages Conduct deletes it, for good: where its person
    stands is worked out without it from then on. Edits name the revision they read.
  - `conduct_links`, `conduct_activity` and `conduct_responses` store the current encrypted
    invitation, delivery and response history, and final receipt including any refusal date.
    A response holds its immutable PDF and backup ID. Its foreign key locks the completed
    revision even if an older installation tries to edit the paper record.
  - `conduct_requests`: actor-bound receipts for copy uploads and signatures, committed with
    the mutation. Retrying the same request returns its result; another actor, payload or
    notice cannot reuse it. Receipts cascade with unsigned deletion so an older release can
    still delete unsigned notices.
  - `conduct_copies`: the photo of a writeup's signed paper, which the page shrinks to 2000
    pixels before sending. A signed writeup's photo is replaced whole, the one before kept
    nowhere, and keeping one moves the writeup to its next revision.
  - `conduct_backups`: where a paper copy was saved, or for either kind of copy how many tries
    failed, when the last did and why, by its error code, and when the next is due.
    `conduct_backup_folders`: the folders the copies go in, each by its ID where the DSP keeps
    its files (migration 2). `conduct_backup_replaced`: copies saved of photos since replaced,
    each waiting to be taken back, with its failed tries (migration 4).
- **Settings** (`backend/settings.rs`), on its own page of Settings (`?tab=conduct`), behind
  `conduct.manage`: `conduct.categories`, the categories with their step down, drawn by
  `frontend/settings/CategoriesSection.tsx` and saved through Conduct's own routes; and
  `conduct.backup`, whose one field, `signed_copies`, off until someone turns it on, backs signed
  copies up. `frontend/settings/BackupSection.tsx` draws it only while something keeps the
  DSP's files: a switch that names what keeps them and where, as `files` says, and saves once
  it's flipped; and, while the backup is failing, why and how many copies wait.
- **Backup** (`backend/backups.rs`): while the DSP chose it, every minute the photos of signed
  writeups not yet saved go where the DSP keeps its files, 20 a pass for each DSP, those signed
  before it chose to as well: into `Writeups`, the person's folder inside it, named as the
  directory knows them now, and the category's inside theirs, each file named for the writeup's
  date and tier (`2026-11-02 Written.jpg`), from whoever marked it signed. The activity log
  is given "a driver's folder" for a person's folder, never their name: it keeps no one's
  disciplinary record. A writeup signed before photos were needed, and without one since, has
  nothing to save. Marking one signed never waits on it. A folder is known
  by its ID, so one renamed or moved still takes its copies, and one no longer there is made
  again. A try that fails is reported (`conduct.backup_failed`) and waits a minute, five,
  fifteen, an hour, then six hours between tries, for as long as it isn't saved; the rest of
  the pass waits for the next. While what keeps the DSP's files says it can't, nothing is
  tried. What's saved is everyone's who sees those files, and is never changed: Conduct keeps
  its own copy. A photo replaced is saved as a new copy, beside the one before, and the pass
  after that one is saved moves the one before to the trash, as whoever replaced it; one that
  can't be waits as a failed save does. The DSP's files are never left without the latest
  copy saved. A copy saved as its photo is replaced is taken back the same way. Otherwise a
  copy is taken back only as its writeup is deleted, while the DSP still backs its copies up,
  each copy of it waiting to go with it: moved to the trash of where the files are kept, as
  the member deleting it, before the writeup goes. While it can't be, the deletion is refused (`conduct_copy_not_removed`) and
  nothing is deleted; one already gone from the DSP's files doesn't keep its writeup. With the
  backup off, the copy saved stays where it is. A copy saved in the moment its writeup was
  deleted goes with it. Switched off, as Conduct itself or the DSP disabled, the backup
  stops before the next thing it would send, in a pass under way too, and what was saved stays.
- **Activity log:** a category added, changed, retired or restored, a writeup deleted, and a
  photo of a signed one replaced or added, under Settings (`frontend/audit-wording.ts`). A writeup keeps who wrote it and who marked it signed
  itself.

## Where things are

- `backend/electronic/`, `frontend/electronic/` and `backend/pdf.rs` handle delivery, employee
  responses, and original and completed documents.
- `backend/standing.rs`: the tier rules, climbing and stepping down: where each person stands in
  each category, when they next step down, and where they stood before each writeup.
- `backend/categories.rs`, `writeups.rs`, `copies.rs`, `requests.rs`: their storage, revision
  checks and retry receipts.
- `backend/history.rs`: paginated history, date-specific drafting and category policy impact.
- `backend/backups.rs`: backing signed copies up, and how it's going.
- `backend/overview.rs`: compact summaries, with people as the directory knows them now.
- `backend/demo.rs`: what a development or preview DSP starts with: three drivers written up in
  four categories, at every tier, signed and not.
- `frontend/writeups/`: photo preview, rotation and retake before signing or replacing a signed
  one's; cancellation during preparation and a non-dismissible commit phase
  (`usePhotoSave.ts`); signed photos with explicit retry and enlargement.
- `frontend/tiers.ts`: how tiers read and climb on the page, from what the server works out,
  and what a writeup prints.
- `frontend/notice/`: the notice, laid out in points as the DSP's own form so it prints on one
  letter page, a section too long for its four lines shrinking to fit, with printing refused below 7pt
  and all saved text preserved; responsive width fitting and an enlarged reading view; its fixed wording in
  `wording.ts`; printing it alone; and in `api/fonts/`, the free fonts it falls back on where a
  computer lacks Arial Narrow, Arial or Snell Roundhand, each with its license.
- `frontend/compose/`: the writeup form, searchable driver picker and directly editable
  template blanks, with full-text editing and client-side section limits, and a Last coached box
  that adds a line with the date to fill to the prior discussion, or takes it out. Choosing Pending
  further investigation on a Final warning appends an editable sentence to the end of corrective
  action. Switching away removes the sentence if it is still intact. `draft.ts` fills the form as
  a person and a category are chosen, keeping whatever someone changed. A new writeup not saved yet stays in the browser's tab
  (`kept.ts`, on the shell's `runtime/unfinished.ts`), its text and the driver's code, never their
  name, until it's saved, discarded, its writer signs out or it's a day old: a reload, or signing
  in again after the session ended by itself, opens the form with it.
- `frontend/drivers/`, `frontend/writeups/`, `frontend/settings/`: each screen;
  `settings/StepDown.tsx` sets a category's step down.
