# Schedules

Every shift Amazon's Scheduling lists for the DSP's drivers, collected from Cortex's week view,
with every change to one kept: who was on which shift, a backup or time off, on each day, and
when that changed. Internally it is `shifts`; the dashboard calls it Schedules. It has no page
of its own yet: the week is collected, on demand and by its rules, from Settings' Collectors
page.

- **Switch:** `shifts`, off for every DSP until the platform owner switches it on. It needs the
  `shifts` connection (Cortex), which switches on with it.
- **Permission:** `shifts.collect`, to see when schedules were collected, collect them on demand
  and set when they're collected, on the Collectors page (its keeper's `permission` and
  `schedules`).
- **API:** none of its own. The week is collected, and its schedule set, as the `shifts`
  collection on core's Collectors routes; what it collects, as the Collectors page shows under
  it, is `frontend/collected.ts` (the `collected` slot).
- **Collection:** Cortex's `shifts` reads the Sunday-to-Saturday week holding the day it runs
  at the DSP's station and the week after, in one request, so a Saturday's read knows who works
  on the Sunday: no backfill, and no further ahead. It reads the roster the week
  view draws, `/schedulingV2/home/api/v4/rosters`, over plain HTTP with the session the job's
  browser started from, at the station's service area, which discovery finds once and keeps
  for the next collections, as Daily Performance's does. The roster answers for the signed-in
  account at that service area, so it is read only for an account that sees one company, the
  one whose short code is the DSP's abbreviation, and each row must name that service area. A
  roster naming no driver is refused as a read that failed. Weeks with nothing scheduled yet
  are kept as read; a read that lists nothing after its days listed shifts is refused
  (`shifts_week_emptied`) rather than taken to mean every shift was removed. The
  week view's spreadsheet download is built in the page from this same roster: its "Shifts &
  Availability" sheet is these assignments. Its "Rostered Work Blocks", and drivers' emails and
  phones, are read but not kept.
- **Measured** on a live DSP's session (127 drivers, 482 assignments): one read of about 1.1 s
  and 528 KB. Two weeks answer as fast; four are refused.
- **Schedules:** only the DSP's own, set on the Collectors page; Schedules makes none.
- **Data:** in a database of its own beside Cortex's:
  - `shift_assignments`, each assignment by Amazon's id (`mappingId`), as the newest read of its
    day had it: the driver by transporter ID, with their name and the DSP's ID for them, the
    day, the shift, whether they're on it, a backup or off (`kind`), its start and length in
    minutes, the note, and the assignment as Amazon sent it. One a later read of its day no
    longer lists keeps its row, with `listed` 0.
  - `shift_changes`, every assignment a read found added, changed or removed, with what it was
    before and after. A change in a driver's name alone is no change.
  - `shift_runs`, each read: its first and last day (`week_start`, the Sunday of the week it
    ran in, and `week_end`, the Saturday of the week after), the station's service area, and
    how many drivers, assignments and changes it found. A read older than another of any of its
    days, finishing last, changes nothing: last week's read shares a week with this week's.
- **Log:** none of its own: Collect now is core's, on the Collectors page.
- **Exposed:** `scheduled_shifts`, through its contract in `contract/` (`dispatch-shifts-contract`),
  for any feature or agent tool, while it's on for the DSP: everyone scheduled on a day, each by
  their transporter ID and name, on a shift, a backup or off, with the shift's name, its
  earliest start, latest possible end and whether its schedule is published, the earliest start first, and when the
  newest read holding that day finished. Amazon assigns an unavailable day as `PRIMARY` as well
  as `TIMEOFF`; it is off whatever its kind. It answers from that read's service area alone, and
  leaves out an assignment no longer listed, one Amazon no longer calls active, and one of a
  kind or shift type it doesn't know. A day no read holds is unknown (`None`), not empty; a day that isn't
  YYYY-MM-DD is refused `invalid_date`. `read_again` queues a read now, as nobody's, once for the
  caller's key, for one who needs the schedule fresh before acting on it; it's refused as any
  collection is while Amazon isn't connected or the DSP's station isn't set, and the day's later
  `read_at` says it's done.
