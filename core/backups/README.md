# Backups

Each DSP's backups, which only the platform owner sees and sets, on the DSP's Backups tab of the
platform owner's DSPs page. A DSP has a schedule of its own: rules each on days of the week or
dates of the month (1 to 31, and its last day; a date a month doesn't have runs on its last day),
at set times or every so often between two times, where the DSP is (`backend/when.rs`). Each rule
keeps what it takes forever, for some days, weeks, months or years, or as its last few, and holds
all of the DSP but what it leaves out. Every DSP starts with one rule: every day at 2:00 AM, kept
30 days, all but its pictures. Back up now takes one by hand, kept 30 days, holding everything.

Dispatch's own data, the platform's databases (accounts, jobs and the backups' history) and its
keys, is one more backup, of `platform`: taken, sealed, sent and let go of by the same code, every
day at 2:00 AM where the server is, kept 30 days. It's on no DSP's tab. It holds only the
databases and keys in `data/platform` and the environment's own data folder: no DSP's folder,
`cache`, log, release or browser profile, and none of the settings the server starts with.

## Where backups are kept

Backups go to a bucket of their own, never the pictures' bucket, with a token of its own, and are
sealed with a key of their own, which the platform owner keeps off the server too: with the bucket
and the key alone, every backup reads back. The environment names them
(`DISPATCH_PRODUCTION_` or `DISPATCH_DEV_` before each):

- `BACKUPS_R2_ACCOUNT_ID`, `BACKUPS_R2_BUCKET`, `BACKUPS_R2_ACCESS_KEY_ID`,
  `BACKUPS_R2_SECRET_ACCESS_KEY`: the bucket and its token.
- `BACKUPS_KEY`: 64 hexadecimal digits, 32 random bytes (`openssl rand -hex 32`).

None set, no backup is taken and the tab says so. Only some set, the server refuses to start.

## What a backup holds

What a backup can hold comes from the registry, never a list here: the DSP's own data
(`dispatch`, always), each collector's database and each feature's added databases under their
own names, its saved logins (its connections' sealed credentials and the key beside them; the
browsers' signed-in profiles aren't held, as a browser in use can't be copied whole, and they sign
in again with these), and its pictures (files its features keep beside their databases,
and those kept in the object store). `cache`, what its owners collect again, is never held.

Each file is copied while the server runs, a database as SQLite copies one in use, then
compressed and sealed with AES-256-GCM in pieces bound to their place and the DSP
(`backend/seal.rs`). It's kept by a keyed hash of what it holds and of the DSP's generation, a
random name kept with its schedule and new with each platform database, so a file that hasn't
changed isn't sent again, and a server started over with an empty database never shares, nor
lets go of, a file of an older one's backups. Each file is read back once sent, and opened, before
the backup counts as taken. Then the backup's description is kept beside them, sealed the same
way: the DSP as the platform knows it, its features, the release that took it, its generation,
the platform's key its people's authenticator apps are sealed with, and each file with what it
belongs to. Last, the bucket is given an entry that lists the backup (`backend/listing.rs`), as a
description is named and sealed for its backup's ID, which nothing else in the bucket says. A
restore needs nothing else. A downloaded backup holds the same description, but the platform's
key. A backup taken before there were entries is restored by its ID, on a platform that knows it.

## Ownership

- `backend/` owns the backups' SQL, their schedule, taking, keeping and letting go of them,
  restoring them, and the zip a backup is downloaded as. What takes them (`keeper.rs`) runs beside the server,
  outside requests, once a minute or at once when one is asked for by hand, one at a time.
- `api/` owns the routes, Rust wire types, generated TypeScript and the browser's calls.
- The Backups tab is the platform owner's (`core/platform_owner/frontend/dsps/DspBackupsTab.tsx`,
  with its own rule editor, calendar and styles beside it), calling these routes through
  `api/client.ts`. Its timing model and timing controls are shared with the Collectors page in the shell; monthly dates, retention and included data stay here.
- `migrations/platform/0026_dsp_backups.sql` adds the schedules, rules and backups to the
  platform database, beside each DSP's folder, so a restore of that folder neither forgets the
  backups taken since nor moves when they run.

## Keeping and letting go

Each backup expires as its rule says, a month as the calendar has it. Once it has, its
entry goes, then its description, then each file it held that no backup kept longer holds, then its row: a pass
cut short leaves what's left to the next. Only files a backup the platform knows held are let go
of. A backup notes each file before it sends it, so one that fails, or that the server stopping
cuts short, holds what it sent until it expires, 30 days on, and its rule runs again within the
hour. A backup waiting its turn leaves out what its rule did when it was asked for. Deleting a DSP forgets its schedule but keeps its backups until each expires.

## Limits

The files beside a DSP's databases and its pictures are taken both before and after the
databases are copied. A file created after the first look, named in the database copy and then
replaced and deleted before the second, all while one backup is copied, isn't held by it: the
next backup holds the state as it settles.

## Restoring

An operator restores a backup on the server while it's stopped, from the bucket and the key
alone: `dispatch-backend backups list` says what the bucket holds, and `backups restore <id>` puts
one back (`backend/restore.rs`; [the steps](../../ops/restoring-a-backup.md)). Dispatch's own data
goes into a root that has none, a DSP into a platform where it has no folder. What's there already
is never written over or deleted: the restore names what's in the way and stops, as it does where
the platform's database or its key is missing.

Everything is put together in `.restoring`, in the server's root: each file opened with the key and
held to its size and hash, each database checked by SQLite and migrated as a server starting
would. Only once all is there does it move into place, in one step. A DSP's row comes right after
its folder, then its waiting work is cancelled. Until all that is done the DSP is as one whose setup
failed, which no server uses and nobody signs in to, and an empty file beside its folder,
`dsps/<id>.restoring`, has the DSPs page's Retry refuse it (`restore_unfinished`): a restore cut
short there is run again. A backup a newer release took is refused. An entry of the listing that doesn't open is counted
and passed over. Who was signed in is signed out, and work that was waiting is cancelled.

- **Dispatch's own data** comes back with its key. Its DSPs' folders aren't in it, so each waits as
  one whose setup failed until its own backup is restored. The backups the bucket holds that its
  history doesn't know yet, taken since it was copied, are added to it, to expire as they would
  have. One whose description is missing or damaged is named and left out, and a bucket that
  doesn't answer stops the restore, to be run again.
- **A DSP** comes back with its row, its features and what they keep platform-wide
  (`deleting.restored`). What another DSP has taken since stays that DSP's: the restored one forgets
  a Slack workspace, and a person's code stops the restore. On a platform with another key, its
  people's authenticator apps are sealed again with that one. What only the platform's data kept of a DSP that was deleted, as its backup
  schedule and its log, doesn't come back with it; Slack has to be connected again; and its
  pictures, deleted with it, come back only from a backup that holds them, which the first rule's
  don't.
- **Its pictures in the object store** that came since the backup are kept for 30 days, though it
  names none of them, so the folder it took the place of can still be put back.
- A database the backup left out starts empty, and pictures kept in the object store come back to
  the server's disk, from where upkeep copies them there again.
