# Storage kept only for a rollback

Production rolls back one release, so a table or column the release before still reads or
writes can't be dropped in the release that stops using it: it goes one release later. This is
the one list of what waits for that. Add a row in the PR that stops using something, and remove
it in the PR whose migration drops it.

As of 2026-12-09, with v0.0.63 the newest release.

| Storage                                                                                                | Database       | Since                                               | Why it stays                                                                                                                                  | Where it says so                                                                             |
| ------------------------------------------------------------------------------------------------------ | -------------- | --------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------- |
| `schedules`                                                                                            | a DSP's Paycom | Not read or written from v0.0.64 (#1182)            | v0.0.63 writes its row for a new DSP and updates it when Paycom is disconnected.                                                              | `collectors/paycom/collector.rs`                                                             |
| `paycom_payloads`, `paycom_timecard_payload_refs`, `paycom_employee_sync_payload_refs`, their triggers | a DSP's Paycom | Never written; not read from v0.0.64                | v0.0.63 joins them on every timecard read.                                                                                                    | `features/timecard/README.md`                                                                |
| `meal_delivery_events`, `meal_breaks`, the trigger `minimize_legacy_meal_publication`                  | a DSP's Cortex | Empty since the baseline                            | The baseline creates them for a release that refuses to start without them; the trigger empties what it writes.                               | `collectors/cortex/migrations/cortex/0001_baseline.sql`                                      |
| `person_titles`                                                                                        | a DSP's        | Not written since `person_roles` (#592)             | The release before `person_roles` read it.                                                                                                    | `features/driver_match/migrations/dsp/0004_person_roles.sql`                                 |
| `phones_devices.texting`, `phones_pairings.line_texting`                                               | a DSP's        | Written, read by nothing                            | The release before files another line's texts only where these say so.                                                                        | `features/communications/backend/phone/storage/devices.rs`                                   |
| `phones_texts.change`                                                                                  | a DSP's        | Written on every change, read by nothing            | Nothing needs it; it is `NOT NULL`, so it goes with a rebuild of the table, not by leaving it unwritten.                                      | `features/communications/backend/phone/storage/texts.rs`                                     |
| `collection_schedules.name`, `collection_schedules.anchor`                                             | a DSP's        | Written on every save; nothing uses them since #574 | The release before #574 read a schedule's name and first run.                                                                                 | `core/collection/backend/schedules/storage.rs`                                               |
| `passkeys`                                                                                             | the platform's | Not read or written since `account_passkeys` (#268) | The release before #268 kept each passkey there.                                                                                              | `core/accounts/migrations/platform/0008_security_hardening.sql`                              |
| the nine `support_*` tables                                                                            | the platform's | Not read or written from the release after v0.0.74  | v0.0.74 uses them. They go with the worker's file list and a DSP profile's `aiSupportHidden`, once Production runs the release after v0.0.74. | `core/db/backend/schema.rs`, `ops/host-manager/src/support.rs`, `core/accounts/api/types.rs` |
| `stops`, `tasks`, `addresses`, `unknown_stops`                                                         | `routelive`    | Not read or written from v0.0.75, only emptied      | v0.0.74 writes and reads them with each live read, and refuses a live database without them.                                                  | `features/routes/README.md`                                                                  |
| `route_raw`                                                                                            | `routelive`    | Two empty lists, read by nothing from v0.0.75       | v0.0.74 ends a live day by saving it from its lists: with none it never ends it, nor reads another.                                           | `features/routes/backend/responses.rs`                                                       |
| `stops`, `package_days`, `addresses`, `staged_addresses`                                               | `routedata`    | Not read or written from v0.0.75, only emptied      | v0.0.74 writes them with each day, reads an itinerary or a package through them, and refuses a database without `stops` or `addresses`.       | `features/routes/README.md`                                                                  |
| `tasks_tracking`, an index, and the views `deliveries` and `driver_stops`                              | `routedata`    | Not read from v0.0.75                               | v0.0.74 finds a package's tasks by the index. No release reads the views: they go before the tables they read.                                | `features/routes/README.md`                                                                  |
| `tasks_pruned` of `route_publications`                                                                 | `routedata`    | Written 1, read by nothing from v0.0.75             | v0.0.74 reads by it whether a day's delivered tasks have rows.                                                                                | `features/routes/backend/storage/commands.rs`                                                |
| the rows of `tasks` with `active` 0, and `tasks_removed`, their index                                  | `routedata`    | Written; counted only on a day v0.0.74 saved        | v0.0.74 counts them on every read of a route, as `removed` of `driver_days` now says.                                                         | `features/routes/README.md`                                                                  |
| `summary` of `routes` and of `itineraries`, in `routedata` and `routelive`                             | a DSP's routes | Written `{}`, read by nothing                       | They are `NOT NULL`, so they go with a rebuild of their tables, not by leaving them unwritten.                                                | `features/routes/backend/rows.rs`                                                            |

A drop is its own migration, never an edit of a shipped one, and it comes with the table's
removal from its owner's manifest, the schema snapshot and this list.

## Left by the move of each DSP's people

When each DSP's people moved into its own directory in v0.0.29 (#398), the move copied them and
left the platform's rows where they were. The platform's directory admits its owners alone
(`admitted` in `core/accounts/backend/sessions.rs`), so nobody signs in with any of them.

A restore takes a backup from v0.0.29 or later, whose DSPs hold their own people, and refuses an
older one as `backup_older_than_v0_0_29` before it writes anything
(`core/server/backend/operations/backup.rs`). To open any backup from before v0.0.36, restore it
with v0.0.38, start that release on it and back it up again. That start moves the people, and
v0.0.38 is the last release to also carry over the preferences kept before Settings and import
Weekly Scorecard's retired database (#995): a later one skips both and says nothing.

So nothing reads these rows to sign anyone in or to restore, and they wait for a deletion of
their own:

- The `roles`, `memberships` and `invitations` of each DSP. Deleting a DSP reads its
  `memberships` for which of its people are in no other DSP.
- The `users`, `authenticator_apps`, `recovery_codes` and `account_passkeys` of everyone who
  isn't a platform owner, so their password hashes, encrypted authenticator secrets,
  recovery-code hashes, and each passkey with the name its owner gave it. A `users` row that the
  platform's log or an invitation still names stays for its name, as `forget_legacy_people`
  (`core/accounts/backend/directories.rs`) keeps it when a DSP is deleted; its password hash is a
  column of that row, so it is gone only once `password` is overwritten with a value no password
  matches.

Their sign-ins there went on their own: upkeep deletes each expired row of `sessions`
(`core/collection/backend/jobs/maintenance.rs`).
