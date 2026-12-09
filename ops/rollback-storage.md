# Storage kept only for a rollback

Production rolls back one release, so a table or column the release before still reads or
writes can't be dropped in the release that stops using it: it goes one release later. This is
the one list of what waits for that. Add a row in the PR that stops using something, and remove
it in the PR whose migration drops it.

As of 2026-12-09, with v0.0.63 the newest release.

| Storage                                                                                                | Database       | Since                                               | Why it stays                                                                                                    | Where it says so                                                |
| ------------------------------------------------------------------------------------------------------ | -------------- | --------------------------------------------------- | --------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------- |
| `schedules`                                                                                            | a DSP's Paycom | Not read or written from v0.0.64 (#1182)            | v0.0.63 writes its row for a new DSP and updates it when Paycom is disconnected.                                | `collectors/paycom/collector.rs`                                |
| `paycom_payloads`, `paycom_timecard_payload_refs`, `paycom_employee_sync_payload_refs`, their triggers | a DSP's Paycom | Never written; not read from v0.0.64                | v0.0.63 joins them on every timecard read.                                                                      | `features/timecard/README.md`                                   |
| `meal_delivery_events`, `meal_breaks`, the trigger `minimize_legacy_meal_publication`                  | a DSP's Cortex | Empty since the baseline                            | The baseline creates them for a release that refuses to start without them; the trigger empties what it writes. | `collectors/cortex/migrations/cortex/0001_baseline.sql`         |
| `person_titles`                                                                                        | a DSP's        | Not written since `person_roles` (#592)             | The release before `person_roles` read it.                                                                      | `features/driver_match/migrations/dsp/0004_person_roles.sql`    |
| `phones_devices.texting`, `phones_pairings.line_texting`                                               | a DSP's        | Written, read by nothing                            | The release before files another line's texts only where these say so.                                          | `features/communications/backend/phone/storage/devices.rs`      |
| `phones_texts.change`                                                                                  | a DSP's        | Written on every change, read by nothing            | Nothing needs it; it is `NOT NULL`, so it goes with a rebuild of the table, not by leaving it unwritten.        | `features/communications/backend/phone/storage/texts.rs`        |
| `collection_schedules.name`, `collection_schedules.anchor`                                             | a DSP's        | Written on every save; nothing uses them since #574 | The release before #574 read a schedule's name and first run.                                                   | `core/collection/backend/schedules/storage.rs`                  |
| `passkeys`                                                                                             | the platform's | Not read or written since `account_passkeys` (#268) | The release before #268 kept each passkey there.                                                                | `core/accounts/migrations/platform/0008_security_hardening.sql` |

A drop is its own migration, never an edit of a shipped one, and it comes with the table's
removal from its owner's manifest, the schema snapshot and this list.

## Left by the move of each DSP's people

When each DSP's people moved into its own directory in v0.0.29 (#398), the move copied them and
left the platform's rows where they were. The platform's directory admits its owners alone
(`admitted` in `core/accounts/backend/sessions.rs`), so nobody signs in with any of them.

- Kept for an older backup: the `roles`, `memberships` and `invitations` of each DSP, and the
  `users`, `authenticator_apps` and `recovery_codes` of everyone who isn't a platform owner, so
  their password hashes, encrypted authenticator secrets and recovery-code hashes. They are what
  the move reads for a DSP restored from a backup older than v0.0.29
  (`core/accounts/backend/directories.rs`). Once those backups are no longer restored, their
  `authenticator_apps` and `recovery_codes` rows can be deleted, and so can a `users` row that
  nothing names. A `users` row that the platform's log or an invitation still names stays for
  its name, as `forget_legacy_people` keeps it when a DSP is deleted; its password hash is a
  column of that row, so it is gone only once `password` is overwritten with a value no
  password matches.
- Kept for nothing: the same people's `account_passkeys`, each a passkey as it was registered
  and the name its owner gave it. The move never copies them, since a passkey belongs to the
  address it was made at, and nothing reads them. They can go, as deleted rows, in a change of
  their own.

Their sign-ins there went on their own: upkeep deletes each expired row of `sessions`
(`core/collection/backend/jobs/maintenance.rs`).
