# Automations

A DSP sets up private schedule messages once in Automations. **Shift reminder** runs
daily for tomorrow. **Next week's schedule** runs on a chosen weekday for the following
Sunday through Saturday. **This week's schedule** runs on a chosen weekday for that day
through Saturday. All use the DSP's timezone. Each automation has its own message,
delivery settings and History, with one row per person. A template's `covers` says which
days it is about, and so whether it is weekly.

Setup and Quick edit show searchable recipients for the latest published schedule
on file, with the resolved destination, sender and personalized message. Skips are
listed separately. Enabled automations preview the next available send, accounting
for the DSP clock and claimed runs. Paused and manual ones preview a run today.
Run now refreshes the schedule before confirmation. Review and Run now share
an alphabetical roster with up to four columns. Offline phones still count under
SMS. Skipped employees cannot be selected. With a search or filter active, bulk
selection changes only matching employees, and the send count covers all selections.

**Send test** offers an employee's schedule or a sample. Choose one scheduled employee
or open their details in Review. The employee test uses the latest published schedule
on file, the draft wording and that employee's delivery settings. An immediate shift
reminder always covers tomorrow in the DSP's timezone. After the cutoff, Review
still shows the next scheduled run. Use Send test to pick from tomorrow's drivers.
POST `/test/employee`
checks the signed preview against the current schedule and contacts and resolves the
recipient again. It refuses a changed preview, unavailable sender or ambiguous destination.
It queues only that employee's message and leaves the normal schedule and run history
untouched. The employee can still receive the regular reminder.
Communications holds the employee test until the queue and its channel-only audit
event have both committed. A retry from the same dialog uses the same request key.
Recovery keeps the original ten-minute deadline.

**Sample message** uses a sample from GET `/preview?sample=1` with the draft message.
This read does not load employee data. Choose a member of the selected workspace
or type a phone number for SMS. Slack with SMS fallback offers both channels,
subject to sender access. A test goes to one destination and never claims a run.

**Manual only** saves any template without a schedule (empty `sendAt`, disabled).
Managers can also run a saved scheduled automation early. POST `/{id}/prepare`
requests a fresh read. GET `/{id}/review?ticket=…` returns the checklist when ready.
Migration 3 adds a 15-minute review per manager and automation and records who ran it.
POST `/{id}/run` verifies the review revision and selected employee codes against
the current audience and destinations. Only the checked messages are queued.
This claims the same daily or weekly slot as a scheduled run, so unchecked people
stay out of this run without changing future schedules.

- Optional switch `automations`. Owners can grant `automations.view` for the list,
  preview and last 30 runs, or `automations.manage` for setup, switching, deletion
  and test sends. A test also needs the chosen phone's
  `may_text` permission or `communications.use` for an active Slack member.
- `GET /api/dsp/automations` returns templates, automations, connected phones and
  workspaces. Under it, GET `/preview` reads the schedule, GET `/{id}/runs` counts
  how each run went and `/{id}/runs/{run}` lists one's messages. POST to the base creates, `/{id}/save` edits,
  `/{id}/switch` only turns one on or off, `/{id}/delete` removes and `/test` queues a single test. Setup, tests and run results are audited. Test events
  record the channel without the sender or recipient address.
- In each DSP database, `automations` keeps the template, settings, time, message
  and when it became due. Migration 2 adds `options` for the weekday, formatting,
  default delivery and per-person overrides. Existing reminders keep their phone.
  `automations_runs` keeps the run's day and status. `automations_texts` keeps each
  message, channel, unique request key and any reason for skipping a recipient.
  Migration 4 renames each saved "Weekly schedule" to "Next week's schedule".
  Communications owns delivery and provides the current outcome.

## Delivery

The default can be SMS from a specific connected phone, a Slack DM in one workspace
under the chosen app display name, or Slack with SMS fallback. Customize replaces
the default for that driver on this automation until Use default restores it.
Selections use the directory person's code. Personal numbers in the preview show
only the last four digits. Matching endings also show the dialing region and
position in the driver's phone list. The server signs contact selectors and manual review
revisions so the masked numbers cannot be checked against a public digest.
A selected number must still belong to the same person
at send time. Shared numbers are excluded, even when the other profile is offboarded.
Preview, Run now and History distinguish a missing profile, missing or invalid number,
shared number, offboarded conflict and unavailable saved destination. Managers with Driver
Match access can review a phone conflict in another tab. Refresh recipients rechecks the
open manual review and leaves newly eligible people unchecked. A Slack destination must be an active
account matched to the driver in the selected workspace. Fallback applies only
when no account matches. An ambiguous account, removed pinned account, unavailable
workspace or uncertain Slack delivery never triggers a second message.

## Scheduled runs

Every minute, a pass checks enabled automations. Times before enabling or rescheduling
are ignored. A run starts at most once per local day and skips if over 30 minutes late.
A weekly run already sent for that week is not repeated after changing weekdays.
An automation whose template this version does not know, as after a rollback, never runs.
The run asks `scheduled_shifts` for a fresh read, waiting up to 15 minutes. A weekly
send needs every day it lists from one read (seven for next week, the days left for
this week), no unpublished work or backup assignments, and at least one included shift. A read cannot detect assignments absent from the
source. Turning off an automation while it waits cancels that run.

Only published working shifts and opted-in backups count. A daily reminder uses the
first regular shift, otherwise the first backup, identified as a backup. A weekly
message lists all included shifts by date and time, optionally with names and days
off. The message can contain up to 600 characters before substitution. Both offer
`{first_name}`. Daily adds `{day}`, `{shift_start}`, `{shift_name}`. Weekly adds
`{week_dates}` and `{weekly_schedule}`. `{week_dates}` reads "Dec 20 - Dec 26", or
"Dec 26" for a This week's schedule sent on its Saturday.

Requests through `automated_texts` and run completion share a transaction. The
delivery deadline is two hours after queueing. History distinguishes SMS, Slack
and SMS fallback, including skipped and failed recipients. Slack acceptance is Sent.

While a run is reading or sending, visible History refreshes every five seconds. The estimate
uses the longest remaining queue across the run's phones and Slack workspaces, counting earlier
traffic and current slowdowns. A disconnected phone hides the estimate until it checks in.
Filter by status, search employees and expand a row to see its message.
