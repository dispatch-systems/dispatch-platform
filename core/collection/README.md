# Collection

The job engine, schedules, live results, live readers, metrics, the collection
browser and the Connections and Collectors pages. It runs what the registry's collectors declare and hands each
result to the one feature that keeps it, naming neither. A collection runs only while the
feature that keeps it is on, and each feature serves its own jobs under routes core builds for
it; its schedules are set on the Collectors page, through core's routes.
What a browser or a site sends is untrusted input, and a job's metrics keep only timings,
counts, memory and fixed labels: what failed, how a collector that reads in more than one
way read it, and why it fell back from its first way.

A page follows its collections live with `useCollectionUpdates()` (`frontend/live-collection.ts`):
one waiting request on `/api/dsp/collection-updates`, shared by every page and widget following
them at once, which the permissions features list in
`live` may make, wakes as a run ends or a collector shows results partway, and its feature's
`collected` and `collection` cache rules say which reads that refreshes. A member hears only of
the collections kept by features whose `live` permissions it holds, so a hint, such as the
employee code a change names, stays with its feature's readers. A job's status isn't
announced, so a page shows a run's progress by reading its status while it runs.

What a run or a sign-in failed with is a code, which every page words with `failureText`
(`frontend/failures.ts`), naming the provider where it knows it.

Live readers (`backend/readers/`) run what features declare in `live_readers` within the
server, beside the jobs rather than as them (`manifest/README.md`, "Live readers", says what a
feature declares). The server plans each served DSP's reading as it starts, each minute, and at
once when a write switches a feature, saves a DSP's settings or leaves its connection to its
owner; one light task for each DSP whose reader's feature is on and whose schedule is set waits
for each slot of its grid, every interval from its window's start on each day the window opens,
reads, hands a whole read to its reader to keep, and stops each day it started as its window
closes, though that day is no longer one it opens on. A schedule spaced for a while
(`Schedule::spaced`), as while a reader's provider throttles it, is followed within a minute, or at
once when the reader wakes the readers: each read is then as many slots on from the last as that
takes. At most `READS_AT_ONCE` reads run at once across the server, and the stops that end their
days: a stop waits its turn for as long as that takes. A read waits for its turn, and then runs,
for five minutes at most (`TIMEOUT`), however often its DSP reads: a read that can't start within
that misses its slot (`live_reads_busy`), one that runs longer is cut off (`live_read_timeout`),
and one whose turn comes no earlier than its window's close, or once its plan has changed,
doesn't start and leaves no record. A read lets its turn go while
all it does is wait (`readers::aside`), as one its provider throttles does. One that must start
a browser with every browser's place taken waits for the next so too, its time to run standing
still, and fails without one, and its turn again, by when it had to start
(`browser_capacity_busy`). A read the browsers' memory
turned away (`browser_memory_busy`) is logged as `live.read_failed` and tried once more a minute
on, its turn let go meanwhile, while that's within its slot, before the next and its window's
close; the retry starts only with its turn before then. The slot keeps one record: the retry's
once it reads, and the first try's when it doesn't, as when its plan changes or becomes none
meanwhile, or its turn doesn't come.
A DSP's next slot is the first after its last read ended, as that read's record keeps it, so
started again it goes on as it would have without the restart: at its next slot, or at once
when that has passed, with no burst. A task busy for three
of those timeouts without moving on, in a read, a hook or its turn to read, is stopped, letting
go of its turn, and started again alone, its memory made anew, while its DSP still reads; it's
logged as `live.stalled`.

What it keeps is in the environment's jobs database: `live_reads`, each read's day, when it
began, how long it took, and whether it was kept, with what it counted, or why not, by its
code, `live_read_stopped` for one dropped as its reader stopped; and `live_days`, the days each
reader started and stopped for each DSP, and when each one's stop began, which a restart goes on
from. A DSP's records from
before the last three days go as each of its days' reading starts. Its log has `live.started`
and `live.stopped` for each day, and `live.read_failed` with a failed read's code, never what
it read.

How a reader reads for a DSP (`readers::reading`) is its last read, when it began and whether it
was kept; when it reads next, as its task does, the open day's first slot after its last read
ended, or now once that has passed, while the day hasn't stopped, else the start of the next day
its window opens on; and its last failed read, when and its code; none
while it reads nothing for the DSP, as while its feature is off. Settings shows it with the
section that sets the reader's schedule (`Section::reader`), worded as the Collectors page words
a collection's runs (`frontend/live-reading.tsx`), from `GET /api/dsp/live-readers/{reader}`,
under that section's permission.

A test server started with `DISPATCH_FIXTURE_MOVABLE_CLOCK=1`, which only a development server
with fixture providers accepts, lets its platform owner move the readers' clock on to an
instant, never back (`POST /api/platform/live-readers/clock`, `readers::move_clock`): each task
waiting for a time steps again at once, so a test reads at each slot rather than wait for it.
Any other server refuses to move it (`fixture_forbidden`).

A hook's browser (`ProviderBrowser`) is opened as a job's is, through the same limits on
browsers and memory, under the reader's feature's authority: refused while that feature is
off for the DSP or the DSP is inactive, and closed as the reader stops for the DSP, so what a
hook still holds of it fails from then on. It never uses a browser another opened for the DSP
(`connection_busy`), holds its own as a collecting job does, so neither a job nor the idle
sweep takes it, and no job's end closes it; it closes rather than wait for an owner's
verification (`verification_required`), and when dropped. A start dropped partway, as a read
cut off or a check whose page closed, closes what it registered, and its connection, which said
that it was signing in, says again what it did before (`Store::sign_in_cut_off`). What a hook
takes from a sign-in to keep after the browser closes, as a provider's cookies, it binds to
`Store::readable_revision(dsp, provider)`: the connection's revision while it's enabled, none
while it's disabled or left to its owner. Replacing the credentials or disabling the connection
moves it on, so what was taken under another revision is stale and goes unused.

A provider may ask for a person, as with a puzzle, which nothing here answers. Its collector then
fails with `captcha_required`, and the sign-in, collection or live read under way ends with that
and leaves the connection to its owner (`State::left_to_owner`, which a live reader calls itself):
the session saved for the next job goes, and the connection shows the same code. It goes on doing
so until its owner has signed in or replaced its credentials, whatever a check of theirs comes to
short of that (`Store::connection_state`). Until then nothing else goes on with it: what a job or a
live reader's browser would do next is refused by its authority (`ProviderAuthority::check`), so
each job after fails the same and asks the provider nothing, and one signing in meanwhile leaves
the connection as it is. A live reader reads nothing, as the connection has no
`readable_revision`: what it holds of a session goes at once, or it would read on with it once they
have. A connection signed in again meanwhile, at another revision, is left as it is.

A collector whose connection needs no browser, as one that reads its provider's own API with a
key, hands core its own driver for those credentials (`Collector::direct`): core starts no
browser for it, holds no memory for one, and keeps nothing in `state/browsers`, though the
session still takes one of the server's turns, as a job does. Such a driver says what it asks
of its provider as it connects (`Driver::checks`), each check by the collector's own name for
it, and how each went: core keeps that with the connection, in the DSP's settings
(`connection.checks.<provider>`) under the revision it was found at, and a connection's answer
carries it (`checks`), each waiting while it connects, so the collector's card can say which
one failed. New credentials start without them, and ones a collector won't connect with
here are refused before the connection the DSP has is stopped or replaced
(`Store::accepts_credentials`). A connection that signs in through a browser
has none. Requests to such an API go through `http::Http::answer`, which hands back the status
with the body, as an API's refusals are told apart by it. A collector whose provider answers
only the addresses a client has allowed says so (`Collector::allows_by_address`), and its
connection's answer then carries the address this server's requests come from
(`sourceAddress`, `egress::source_address`): the one `DISPATCH_SOURCE_ADDRESS` names, else the
public address its requests leave by, and with fixture providers one reserved for examples.

At most `JOBS_AT_ONCE` jobs collect at once across the server, and `DISPATCH_BROWSER_CAPACITY`
browsers are at work, counted apart: with every browser's place taken, a job that starts with
none, from the session a sign-in saved or with its collector's own driver, still runs. A
browser's place is free again once it closes, though its job reads on, and while it waits on a
person, as a sign-in waiting for a code does; such a job is none of those collecting either, and
once verified goes on when there is room for one more. A job reading with a saved session that
needs a page keeps its attempt and waits where it is for the next place, ahead of the jobs still
queued. A job a person asked for runs before those an automation queued, then the DSP that has
waited longest since its last collection, and a DSP has one job of each collector at a time.

A collector's card (`frontend/ConnectionCard.tsx`) asks for a username and a password, with what
the collector adds, or opens the collector's own dialog (`dialog`), as one that leads a member
through steps. Given how to word them (`checks`), it lists a connection's checks while it
connects and while one has failed, in place of its line of text, with Check again and Setup
steps, which opens the dialog to put the failure right; it says why such a connection failed
there, and not at the top of the page as well. A card may put a word beside its name (`tag`),
and is told where the server runs (`environment`), for what it offers only while it's tried.

Its Connections page is a custom section of a DSP's Settings, `collection.connections`, on the
Connections page: the server shows it to every member, and its component in
`frontend/feature.ts` says whether they have anything there.

Its Collectors page is another, `collection.collectors`, on the shared page `collectors`
(`frontend/collectors/`): every collection whose schedule the member sets, under the collector
that reads it, with its schedule in words, when it ran last and runs next, or what a run under
way says it's doing, on or off, and Collect now; then the sections of Settings that go with it
(`.collection(..)`), which Settings draws there; and under it what the collection collects,
as the feature that keeps it says (the `collected` slot), with how many of each kind its latest
successful run brought, from that run's metrics (`counts`). It follows each collection's end as it comes,
and reads the collections every few seconds while one runs. Who sets a collection's schedule is its keeper's to say (`Keeper::schedules`), and
the page shows only to those holding one of those permissions (`schedulingPermissions`, which
the access catalog generates). No collection is scheduled until a member makes it a rule.

A collection's schedule is its rules (`backend/rules.rs`), each a row of `collection_schedules`:
the days of the week it runs on, then either up to 12 times, or every 30 minutes to 12 hours,
in half hours, from one time to another, the last included; an end before its start runs on
past midnight, and the same as its start all day. Times are where the DSP is: a local time a
clock change repeats runs once, at its first, and one it skips doesn't run. A rule may read
its collection another way when its keeper offers the choice, as Routes' rules read Yesterday
(`routes`) or Today so far (`routes_today`, a schedule alias). The rules are saved together,
against the revision they were read at, and the collection is on or off as a whole; its first
rules start it on once its collector is connected, and off till then, and coming on needs it.
Disconnecting a collector turns off the collections that need it, and connecting it again turns
those same ones back on, which the DSP's settings keep meanwhile (`schedules.paused.<provider>`).
Each row also keeps the one time, or the start and interval, the previous release runs it by,
beside what this release wrote of it, so a row that release wrote, or changed since, reads as
it runs it: one time every day, a repeat all day from its start, or, repeating less often than
a rule may, the times it falls at.

The scheduler queues every rule due in one batch, so the collections due together run
together, each collection once however many of its rules are due: the others it runs for move
on first, so a stop once the batch is queued finds only the first still due, and its run
queued. A rule that can't run yet keeps its run and says why, tried again in a minute. A run
queues its keeper's `scheduled` jobs, handed the name the rule collects by. Timecard's `both`,
which ran Paycom's timecards and Cortex's meal breaks at once, is retired: each of its
schedules becomes one rule of each, timed as it was, as a DSP opens
(`Feature::retired_schedule_aliases`).

Routes, under `/api/dsp/collectors` (`api/routes/collectors.rs`):

- `GET /api/dsp/collectors`: the collections the member sets, in the DSP's timezone.
- `POST …/{collection}/schedule` `{rules, revision}`: replaces its rules. A rule with an `id`
  keeps its row, and unchanged its pending run; one without is new; one left out is removed.
  A stale revision or an unknown id is `schedule_changed`; at most 50 rules a DSP.
- `POST …/{collection}/enabled` `{enabled, revision}`: turns every rule on or off.
- `POST …/{collection}/preview` `{rules}`: their next five runs, unsaved.
- `POST …/{collection}/collect` `{collects, requestId}`: queues now what one run of a rule
  collecting by `collects` queues, under the permission its collection runs under. Its
  `requestId`, as every request's that queues a job, has letters, digits, `-`, `_` and `.` alone, so
  it's never a key of the server's own (`validate::request_id`).

`{collection}` is a collection's own schedule name. The first four are open to a member holding
any collection's schedule permission, then refuse one who lacks that collection's; a save or
switch is logged as `schedule.updated` or `schedule.toggled`, Collect now as
`collection.started`.
