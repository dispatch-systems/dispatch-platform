# Paycom

Employees and timecards, read for one DSP through the sandboxed browser and plain HTTP. Paycom's
timecard page comes without its timecard and asks for it once it has loaded
(`timecard/punch/generateTimeCard`, one answer for one employee and period, naming both), so a
timecard is read either way: that answer asked for directly, or the page rendered and waited for
while anything is still loading, within its thirty seconds. On a first attempt with a roster of
20 or more, a few employees are read both ways and compared: if they agree, the rest are read
from their answers over HTTP, else the whole job goes back to the browser, its metrics saying
why (`fallback`). `collections/timecards/extract.rs` reads the answer and `scripts/timecard.js`
the rendered page, by the same rules, and they change together; prove them against real Paycom
with the `http_extraction_parity` probe.

For a day with any pay code, both page readers keep the leading and additional rows together
in `payRows`, including uncoded rows. Each carries only the pay code, its own hours and the
displayed total, which can cover the entire day. Repeated copies of the same bracketed label
collapse to one. The REST punch reader supplies no such evidence.

However it reads, a collection is as of when it began to: a punch made since may be missing. One
that goes on after a crash is as of when it first began, as it keeps the pages read by then.

A DSP may connect through Paycom's own REST API instead (`connection/rest/`), with the SID and Token
Paycom issues, in place of signing in: no browser runs, and nothing waits for a member's
verification. Paycom answers only the addresses the client allowed, at the one of its three data
centers that holds the client, and only the functions the client switched on, so connecting asks all
three at once, goes on with the one that takes the SID and Token, and asks each function a
collection reads through once: Employee Directory, Employee, Punch History, Punch Audit and Labor
Allocation Categories. When none takes them and one failed, connecting fails as that one did, since
it may be the client's. With a pay period to count from, those are the connection's checks
(`rest::Checks`), which core keeps for its card. The period is the newest one collected, as the
feature that keeps timecards answers, or for a DSP never collected the Sunday its credentials carry
(`periodStart`).

A collection through it (`collections/timecards/api.rs`) brings the same data in the same
shape: the roster from the directory, active people and those on leave, whom signing in leaves
out; the station from the labor allocation category named Delivery Station Code; each position
from the employee's record, read once a day, as the feature that keeps timecards answers with
the positions of a roster collected earlier the same day; and each card from the employee's
punch history (`punches.rs`), a shift's punches kept on the day it began. The same record gives
what the pages don't, as `contacts`: the number Paycom says is a cell phone's, and the
employee's own email address or, without one, their work one. Nothing else in it is read. The
API offers the punches alone, not the hours Paycom's timecard totals, so a day's hours are the
time between each in and its out, plus hours entered without a punch, counted as the timecard
counts them: by the minute each clock showed, its seconds dropped, and each pair rounded to the
hundredth of an hour. The timecard adds one thing these hours leave out, the hour California has
an employer pay for a meal missed or taken late, which nobody worked. Paycom writes a punch's
time as the clock where the DSP is showed it, followed by the offset of its own office, which is
passed over. A transfer to another job clocks nobody out, so a card leaves it out. A punch of a
type not known here is kept with no kind, and its day reads as missing a punch, to be reviewed;
`paycom.punch_type` logs the type. With nothing to list, Paycom answers as if it had failed, its
one error `No Content Found`; any other answer in a shape a collection can't place fails the
read (`paycom_api_unreadable`) rather than becoming a wrong card.

A client may have Paycom round punches, and its timecard then totals the rounded times, which the
punch history doesn't give. The Punch Audit function gives both, `punchtime` as the punch was
made and `effective` as it's totalled, so each collection asks it about twenty of those who
punched and is refused (`paycom_punches_rounded`) when the two differ for more than one punch in
ten, and for more than one in all: such a DSP signs in instead. No client that rounds has been
tried, so its hours aren't worked out from `effective`; prove those with the probe first.

Paycom allows each client ten calls a second and so many a day, for each function; the client
(`rest::Client`) keeps to eight. A throttled request holds back all of them for as long as
Paycom asks, up to a minute, and is given up (`provider_unavailable`) when it is asked for more
or throttled five times over.

The `compare_api_collection` probe proves those hours against Paycom's own totals: it collects
the period last published through the API, with an SID and Token given to it, and counts how its
cards differ from the publication's, printing each function's answer by its shape and never a
record. Hours agreed for the one client tried, apart from the meal hour and punches corrected
since. A card missing the page's pay rows counts toward `payRowsDiffer`, even when its hours,
status and punches agree. Only cards that also match on pay rows count toward `cardsEqual`.
Before another DSP that signs in moves to the API, run it straight after one of its collections.
For some of the employees it also counts how many cards each of the times the Punch Audit function
gives a punch (`punchtime` and `effective`) makes with the hours published.

In fixture mode the Token chooses how connecting goes (`connection/rest/fixture.rs`):
`refused-token` is refused and `punch-history-off` finds that function off.

Its card connects a step at a time (`frontend/PaycomConnect.tsx`): which way, then what to do
in Paycom before anything is entered. Through the API: whom to ask for access, with this
server's address to give them; the five functions to switch on, and where; then the SID and
Token, and the first day of a pay period when the connection's check found none. Signing in:
that each of the five security questions is the PIN's, which is how the sign-in tells them
apart; then the login. The card words the API's checks (`frontend/checks.ts`).
