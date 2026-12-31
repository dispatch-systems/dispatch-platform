# Live Route Data

How far along a DSP's routes are today, read from Cortex as often as it sets, on its days and
inside its window, and kept as live route data through Routes, which keeps it and offers it to
other features (`live_route_data`, Routes' `LiveRouteData`).
The independent Routes collector handles historical reads. Closing a live day does not
start a collection. The live reader runs through core's live readers
(`core/collection/backend/readers/`), outside the job queue.

- **Switch:** `live_route_data` ("Live Routes"), off for every DSP until the platform owner switches it on. It needs
  a route source (Cortex), which switches on with it. On Dev, preview servers using real providers
  never schedule this reader because Dev shares Production's Cortex account. Maps and Address data
  remain available with an empty live roster. The saved schedule and historical Routes collector
  are independent of this safeguard. In fixture mode, switch it on with a station and Cortex
  connected to try the demo day with two drivers.
- The independent `live_route_data.map` ("Maps") switch adds the Live Routes map page. Its `live_route_data.view`
  permission ("View Maps") lets a member see the map. The separate `live_route_data.manage` permission ("Manage Live Routes") is
  for settings. Neither grants the other. Only owners hold them until a role grants them.
- **Settings:** `live_route_data.collection`, "Collection", on its own page of Settings (Settings,
  Features, Live Route Data: `?tab=live-route-data`), behind `live_route_data.manage`
  (`backend/settings.rs`). `days`, the days of the week it reads on, every day by default; `start`
  and `stop`, times where the DSP is, from 08:00 until 21:00 by default; `every`, how often it
  reads, in minutes (0.5, 1, 2 or 5, default 1). A save with no day is refused
  (`live_route_data_days_required`), and one whose stop is no later than its start
  (`live_route_data_window_invalid`), so a window never runs past midnight and each read is a read
  of today. Core keeps the values and records each change as `settings.changed`; saving wakes the
  readers. The section names its reader (`.reader`), so Settings shows under its heading how the
  reader reads for the DSP, as core words it: Last read, when and whether it was kept, Next read,
  and Last error, its code worded where the platform words it; nothing while it reads nothing, as
  with no station.
- **Reading** (`backend/reader.rs`, the live reader `live_route_data.routes`): on each of its days,
  every `every` from the window's start until its stop, while Routes is on, the DSP has a station
  and its Cortex connection may be read with (`Store::readable_revision`), enabled and not waiting
  on its owner; at none else. Each read asks for the two lists Cortex has of the day Routes'
  `live_request` names, a snapshot of today at the DSP's station, which say how far along each route
  is. A route's own stops and packages it never asks for: the day's collection reads those, once. It
  reads:
  - natively, with no browser, with the native reader the last read left, while it reads the scope
    today's request names, or else, as on a day's first read or after a restart, with one made
    from the session the DSP's last sign-in saved (`Reading::saved_session`).
  - With neither, or when that reader finds no key on the page, has its key refused, finds its
    session ended or reads lists that fail the checks, it opens the DSP's Cortex browser
    (`Reading::browser`) and reads them there (`routes::Browser`): natively first, then as the
    application's own page loads and signs them, then by a move. It keeps the native reader that
    browser hands back for the next read, then closes the browser.
  - Cortex unavailable to the native reader fails the read with no browser, keeping the reader.
    Once every read has found it so for ten minutes, the next opens the browser anyway.
  - Cortex asking for a person (HTTP 428) ends the read with no browser, and leaves the connection
    to its owner (`captcha_required`). Whether a read or a job met it, none follows until they sign
    in, and the session the reader held goes.
  - A reader fresh from a browser that fails its first read leaves the next reads to the browser:
    five reads open it, that one among them, before native is tried again.
  - From the second read in a row that opens the browser, whatever for, the DSP's reads come five
    minutes apart at least, until one goes natively; in fixture mode, where none runs, they don't.
    One whose sign-in fails, or is held back as after a refused password, counts as well.
  - It never opens a browser someone else has open for the DSP, such as a member's signing in or
    verifying: the read fails (`connection_busy`) and the next tries again.
  - The native reader serves only the connection revision it was taken under: once the DSP's
    Cortex credentials are replaced, or the connection disabled, it goes unused, and a read taken
    under another revision is never kept, as `keep_live` checks as it writes
    (`connection_changed`). While the connection is disabled, the browser doesn't open
    (`connection_required`).
  - A read without both lists is never kept.
- **A day** starts fresh with the first read. Later polls update the current day in place.
  Closing the window ends map availability and GPS requests. The last work phone assignments
  remain available for Dispatch Phone's handoff. A stopped day stays stopped after restart.
- **Throttling:** a native read refused with HTTP 429 keeps its reader and cooldown for the
  next attempt without opening a browser, including when that was its first native read.
  Longer cooldowns return promptly instead of occupying a shared live-read turn; short retries
  share a two-minute wait budget and leave that turn to another DSP while neither list has
  anything else to do, and each cooldown narrows what every reader of the DSP's Cortex account on
  the server asks for at once, a job among them, from four requests to two, then one, until three
  reads in a row meet no throttle and widen it a step. Cancelling a read during that cooldown keeps
  its reader too. Before native requests resume, the connection revision and complete current route
  request are checked again, including provider, service area and discovery identity; a change
  discards the reader. Reads that meet no throttle keep their parallelism. While the account's gate
  is narrowed, by whatever read it, the DSP's reads are a minute apart at least, then two at its
  narrowest (`routes::pace`), and as often as the DSP chose again once it's widened. The account is
  the one the DSP's last read was in, which the reader keeps in memory.
- **Records:** each read in the jobs database's `live_reads` (core's), with counts and codes only.
  A read the browsers' memory turned away is tried once more within its slot, which keeps the
  retry's record once it reads, and the first try's otherwise (core's).
  A kept read counts the itineraries listed and the rows changed (`listed`, `changed`). It also
  counts `browser` when it opened the DSP's browser, what read the day (`routes_native`,
  `routes_signed` or `routes_signed_moved`, as a job's metrics name them; none in fixture mode), and
  why native reading fell back (`routes_native_no_key`, `_refused`, `_signed_out`, `_unavailable`
  or `_invalid`), each as 1; and what throttling did to a native read, only when it did: the
  requests Cortex throttled (`throttled`) and how many are asked for at once since (`downloads`). A
  failed read keeps its error's code. The days started and stopped are in `live_days`.
- **Health** is recorded per DSP in the kept read's existing counts. Native requests
  include list, session-key, itinerary, task and GPS attempts after admission. The
  `native_*` counts cover requests, total and maximum elapsed milliseconds, failures,
  throttles, interruptions and the first success for a failing endpoint. Byte counts
  measure POST body bytes submitted and successful response bodies before decompression.
  They exclude headers, error bodies and browser traffic. Counts accumulate until the next
  successful list read while the reader is held. No new requests are made to collect them.
  The latest roster's `gps_*` counts show timestamped coverage, missing fixes and the mean
  and oldest usable age in milliseconds. A map with no viewers can have no GPS requests.
  The `tasks_*` counts show missing IDs and tracking on inspected itineraries, plus task
  details requested in answered batches, omitted or ambiguous answers, recoveries and
  confirmed details without a known tote. A missing label alone does not imply an error.
  On consecutive polls, `detail_comparisons` measures how often a fresh itinerary
  has a cached predecessor for the same assignment. `detail_identical` counts
  identical mapped stops including their parcels and ETAs. `detail_skip_candidates`
  counts stable load, progress, remaining, issue, pace and finish signals.
  `detail_skip_misses` counts candidates whose mapped stops actually changed.
  `detail_expanded_candidates` also requires matching task, driver and stop event
  timestamps, execution state, detailed progress, issue categories and pause and
  sequence signals. Missing key events or counts rule out a prediction.
  `detail_refreshes` counts first reads of a poll carrying the last viewed cursor
  and assignment. `detail_would_skip` simulates skipping one of those reads on an
  expanded match, always checking again on the next poll. `detail_would_miss` counts
  proposed skips that would hide a mapped change or a different route or task key.
  The overlapping `detail_changed_*` counts break these misses down by routing
  (including membership changes), delivery, issue, ETA and tote. They count reads,
  not individual packages. Other changes still count toward the total.
  Only the first fetch per itinerary per poll counts. A background fetch or first
  open cannot be a simulated skip. All reads still happen, with no extra probes.
  These counts contain no coordinates, package numbers, contact details or task text.
- **Data:** none of its own: live route data and historical route data are Routes'.
- No extra upkeep or environment settings.

## Live Routes

All reads require `live_route_data.view` on the selected DSP. Responses are never cached by
the dashboard read cache or browser.

- `GET /api/dsp/live-routes` returns the latest kept list with its update time, the DSP's
  timezone and the effective read interval in seconds. The live reader shares one projection
  in memory while the map switch is on. It reads no extra lists for viewers.
  The fleet uses Cortex's remaining count when present. Issues include pickup failures,
  reattempts, missing packages and returns. Detailed issues are grouped by stop.
- `GET /api/dsp/live-route-stops?view=drivers|all|issues` shares a compact index per DSP.
  Drivers reads counts only. All stops reads stop markers. Issues includes each affected
  package's tracking number, category and reason grouped at its stop, including stops
  without coordinates. The tab counts packages and the stop legend counts stops. A plus
  and the route count indicate partial coverage. Station loadouts and station return
  tasks are excluded. Summary counts alone cannot identify an individual package.
- Each kept live poll with Maps enabled starts or resumes one worker per DSP. It
  prepares both stop views in memory even before a dispatcher opens the page.
  It reads new loads first, prioritizing reported exceptions. A changed issue
  count is eligible after 30 seconds. Ordinary progress waits three minutes when
  idle and 30 seconds during viewing. Quiet routes are rechecked after five minutes.
  The scheduled pass tries each itinerary once per poll.
  The worker then rotates between refreshes, pending tote batches and retries,
  skipping any with no work ready. Refreshes prioritize
  changed issue counts over routine progress. New loads and a cold start can
  still show partial coverage.
- A visible stop view renews demand for six seconds. The worker rechecks the live
  switches, schedule, connection and assignment at admission, plus the viewer for
  on-demand work. It waits at least 500 ms after each fleet read, respects the shared
  Cortex gate and yields to driver clicks. Fleet reads never request task details.
  Ordinary tote capture uses the same worker and can reuse those itineraries.
- The index holds up to 65,536 stops independently of the detailed cache. A new roster
  carries only projections under ten minutes old with the same connection, scope,
  transporter and load. Expired routes keep only a retry time so a long sweep can
  reach every new load before rereading them. A replacement or rescue drops the
  old projection. These rows never grant access to a route or parcel. A matching
  cursor omits unchanged rows. Each route has separate All stops and Issues
  projections. Only Issues includes package details.
  A roster can carry its opaque `mapScope` across polls only while every assignment
  continues and no projection expires or drops out. Within that scope and view,
  `since` returns whole changed routes against an explicit base, including empty
  rows when the last issue clears. Other reads get a full snapshot. A scope is
  never an access grant. Each read checks the current viewer and roster.
  All stops can prefix its cursor with `points:` to receive indexed state edits.
  Each row remembers at most 32 edits against its most recent previous revision.
  Older bases, reorders and geometry, address or reason changes get complete rows.
  Identity and assignment checks precede applying a patch. A mismatch retries once
  without a cursor. Each immutable row lazily shares its encoded JSON across authorized
  viewers. Rows larger than 256 bytes per stop plus 256 bytes skip the encoded cache.
  The mounted map keeps one base per view in memory and rechecks access before
  returning to it. A base older than 90 seconds is ineligible for reuse. Scope,
  connection or visibility changes invalidate the bases. No browser storage is used.
  Stops keep their exact coordinates. At street level a large fleet sends only buffered
  markers to the map worker. Fit, selection and counts still use the entire projection.
  A long sidebar mounts the visible rows and neighbors, retaining focus and selection.
  A slow driver opening may read `view=route` with the current roster scope and
  assignment after 120 ms. This reads one existing projection and never queues work.
  Full itinerary reads, interactive priority and the current refresh rate are unchanged.
- Selecting a marker in All stops or Issues uses `live-route-stops?view=stop`
  with the route, assignment, map scope and stop ID. The card reads only retained
  map facts and current task membership. It never starts a scan, opens a route,
  promotes a cached itinerary or requests missing tasks. Each successful map read
  refreshes just the selected card, even when marker states have not changed.
  Closing it, changing selections or losing the live session cancels the read.
  Each marker has a separate in-memory summary of times, counts, the animal flag
  and the farthest valid delivery or attempt scan from its own planned location.
  These summaries expire with the map and never enter the fleet response. Compact
  package rows belong to the current roster only. Notes, codes and totes come from
  its matching tasks in the shift cache. An inherited summary shows no package rows
  until that route has been read again. An unavailable summary leaves the marker
  and Open route usable. Phones omit package rows.

  For synthetic benchmarks set `DISPATCH_FLEET_BENCH=1` and run `dispatchdev test`
  with `--keep --owner live_route_data --file` for `features/live_route_data/tests/backend/overview.rs`
  (also set `RUST_TEST_NOCAPTURE=1`) or `features/live_route_data/tests/browser/live-routes.spec.ts`.
  These cover 75, 150 and 400 routes of 150 stops each. The Rust test compares identical
  JSON for up to 25 concurrent encoders. Browser timings cover the click through
  observation of the total in the page. Timings are diagnostic only.

- GET /api/dsp/live-route-updates waits up to 35 seconds on a DSP topic. A changed roster
  replaces the list. GPS-only changes replace just its position layer. Visibility and
  network changes cancel the wait. On return the map checks the current assignment
  in one Dispatch snapshot before refreshing the open itinerary. A continuing view
  keeps its patch cursor. A failed subscription falls back to a fresh snapshot.
  While viewed, an eligible fleet shares one native locationUpdate POST every 30 seconds
  or slower under account throttling. After five minutes without a fresh fix the last
  confirmed GPS point stays on the map with a clock and its original timestamp. It is
  kept separately from live readings, in memory for this assignment and shift only.
  Assignment changes discard both positions.
  When the roster changes in flight, a reply still serves continuous assignments.
  An assignment that changed away and back cannot inherit the old driver's point.
  The newest usable timestamped location from either list can supply an initial point.
  An untimed fallback expires five minutes after its first observation, even when the lists
  repeat it. A stop or scan never moves a driver.
  Pace follows Cortex Routes. The signed gap is `routeDeliveryProgress.completedStops`
  minus `plannedCompletedStops` on the RMS route summary. Its `progressStatus` sets
  the color and risk filter independently of the gap. An on-time route is separate
  from Ahead. A completed route overrides its last active risk status. A helper
  finishing their own work cannot mark the whole route complete.
  The two lists must agree on the route ID and code and the current driver and
  itinerary. A missing or ambiguous match leaves the driver on the map without
  a guessed pace. Drivers retain their own stop counts and only show a plan tick
  when those counts agree with the route. The legend counts a shared route once,
  even without a reported risk status (`UNKNOWN`). Unconfirmed assignments have
  a null pace and count separately.
  A search or pace filter can show a helper's other assigned route in place of their
  primary one. Opening it still reads that driver's itinerary.
  Vans supplies names by VIN through `amazon_fleet` where available. Only fixture mode without
  a provider URL returns `fixture: true`, for the page's local demo.
- On a fresh visit without positions, the map opens on a U.S. overview. The first
  available positions bring the fleet into view. An empty poll clears the markers
  while keeping the map, its controls and the dispatcher's chosen view.
- `GET /api/dsp/live-routes/{id}` opens one listed itinerary. Its native read shares the
  account gate and checks the session, member, switches, connection revision, scope and current
  roster after admission and before returning data. A missing, stale or foreign route returns 404.
  The reader caches up to 32 opened itineraries per poll across viewers, answering cached hits
  without waiting on other viewers' reads, and clears them on the next poll or a person challenge.
  Opening a background result promotes it. Background tote reads can replace only
  unviewed details. If all 32 have been viewed, tote capture still proceeds.
  Waiting and reading together have a twelve-second limit. Throttling slows the account's reads.
  A person challenge leaves the connection to its owner as on a list read. No browser opens for a
  selection.
  A 250 ms hover or touch-down on a driver can start that same read early. Each map
  allows one speculative read at a time, at most once in five seconds within a roster.
  A click can take over the in-flight read for that assignment. Completed reads are
  reused only through the server's current roster cache.
  The map omits the opening station pickup before numbering stops and indexing
  issues. The itinerary's station address ID takes precedence over the dispatch
  flag. Without either signal, at least two distinct pickup packages must also
  have delivery tasks. Customer returns and mixed delivery stops stay visible.
  Empty UNKNOWN tasks alongside station pickups are ignored. The map opens on
  deliveries and Fit map includes the van and pickups. Loaded deliveries remain Left.
  Opening a stop keeps the filtered list behind its detail view. Previous and next follow
  that list. All locations stay open. Package search steps through matches in place and
  location selection links the list and planned map pins. Only completed stops show lines
  to delivery scans.
  The map sends the assignment timestamp on detail and stop requests. A changed
  assignment returns 404. With an `after` cursor, the server can send changed stops
  and compact estimated-time updates against that exact version. It holds one
  previous poll of bounded comparison bases in memory. Previous task keys are for
  comparison only. Stop lookups always use current membership. A missing base or changed
  stop order returns the full route. The client retries a mismatched patch once
  without a cursor. A hydrated tote or note gets a fresh cursor too.
  Viewers share transient failures per load with a one-second retry delay doubling
  to 15 seconds. Itinerary, background task and open-stop requests have independent
  failure timers. Three distinct loads failing in 30 seconds pause that work for
  15 seconds or longer for background tasks. In-flight network timeouts count.
  Admission waits and viewer cancellation do not. The next demand after the pause
  tests recovery. The DSP turn and account throttle still cover all reads.
  A delivery completed during that wait keeps its pending task lookup while
  it remains on the same load and RMS route. A fresh itinerary removes work
  for parcels no longer assigned to it.
  Background task probes prefer loads without recent failures, then the oldest
  retry. During an outage they wait 30 seconds between the first probes,
  then one minute and at most two minutes. A successful open-stop request can
  also resume the background worker. Task reads group by task type, up to 50
  at once. A service failure or malformed task reply reduces the limit to 25,
  then 12. Each pass tries only disjoint groups and ends after two failures.
  The next pass rotates through the remaining tasks to give untried packages a turn.
  Live counters record failed task batches, their total requested items,
  distinct affected loads per interval, load recoveries and task HTTP errors.
  For open stops and background work separately they count answers and provider
  failures by batch size (1–12, 13–25, 26–50), items and elapsed milliseconds
  for those batches, and locally blocked attempts. Zero values for these extra
  counters are omitted. They contain no parcel or driver identifiers.
  A rejected session stops detail work until the next successful list publication.
- `GET /api/dsp/live-routes/{id}/stops/{stop}` returns tote bags, customer notes and access codes
  for one stop on an opened route via Cortex's `POST /operations/execution/api/tasks/trDetails`.
  Scanned tote labels use the number immediately before the color suffix, preserving
  leading zeros (for example, `YLO 019`). The driver aid stays separate.
  Captured totes and notes live in a bounded, interned in-memory shift cache (`RwLock`) shared
  across viewers for the day; once a tote label is captured before delivery it stays sticky for
  the shift even after Cortex clears `bagName` upon delivery, and resets on a new day or
  connection change. While the map switch is on and the account gate is unthrottled, active routes
  are captured early in the background so delivered stops retain their tote labels.
  Changes in driver, package or location totals, route membership or rescue actions
  reopen just that route. Stop totals are a fallback when package totals are absent.
  An equal-count swap invisible to both lists can be detected on the next fresh
  itinerary open. Only missing task and type pairs are requested again.
  Unanswered tasks remain unknown. Open stops keep the answered parcels and retry
  once after the longer applicable delay (30 seconds for omissions, 15 for service
  errors). Network work stops one second before the stop deadline so access can
  be checked again before returning the available parcels. Closing the stop or
  changing its version cancels the retry. Background work can try again on a
  later poll after five minutes.
  If a pending load lacks its RMS route ID, retry in five minutes, or ten minutes
  for a quiet, not-yet-departed route more than five minutes before its wave.
  A change of wave, activity, departure, rescue, load change or reaching the
  five-minute window wakes the background work on the next roster. An interactive
  read can find the missing ID sooner. Other failure cooldowns are unchanged.
  The last interactive waiter resumes interrupted background work. Unanswered
  task references follow a continuous load across polls, separate from the
  current stop index. A fresh itinerary supersedes them. Confirmed tasks need
  no additional lookups. Task notes and access codes stay specific to the pickup or delivery.
- A roster expires thirty seconds after the next expected interval or when its day stops.
  No live map data is saved to disk. The server keeps no position history or driven path, and
  records no driver, address or package details in logs.

The dashboard uses MapLibre GL JS to draw OpenFreeMap streets, driver dots and stop markers on
WebGL. A live page requests TileJSON and vector tiles from `tiles.openfreemap.org` without cookies
or a referrer. The tile indexes disclose the area in view. Driver and stop markers, addresses and
package details stay in Dispatch. Map labels render locally using the dashboard's bundled Inter
font.
The local demo uses public zoom-14 OpenFreeMap tiles from the `20261220_080001_pt` snapshot,
columns 2893 through 2896 and rows 5980 through 5982. The street segments in
`frontend/map/streets.json` come from those tiles. Only fictional drivers, stops and packages
are placed on them. Map data © [OpenStreetMap contributors](https://www.openstreetmap.org/copyright)
under the Open Database License, via [OpenMapTiles](https://openmaptiles.org/) and
[OpenFreeMap](https://openfreemap.org/).

## Public house numbers

At street level (zoom 17.3 and above), MapLibre can also draw numbers from a single
server-wide US archive. The viewer requests only the visible zoom-16 tiles and reuses them
at closer zooms. Its same-origin GETs to
`/map-tiles/house-numbers/{version}/16/{x}/{y}.mvt` omit credentials, referrers and query
parameters. Only these public tiles, including empty tiles, can be cached for 30 days.
The public tiles contain numbers, positions and optional outline geometry only. No Dispatch account, route, stop or
driver goes into either layer. Going without the archive, an uncovered street or a failed tile leaves
the OpenFreeMap labels available.

The optional **Address data** part of Live Routes adds right-click and long-press to
copy an address for a user with View Maps. The Maps switch alone draws the numbers.
Turning Address data off removes the gesture and blocks direct reads of both address layers. The map loads the
original zoom-14 outline, then just the intersecting number and address tiles. Address points
are at zoom 15 in the same archive. Both the authenticated standalone endpoint
(`/api/dsp/live-routes/addresses/{version}/{x}/{y}`) and the paired endpoint below
read that layer with no-store.
A number from either map source suffices if every label in the building agrees. A point
within one metre of a wall blocks copying unless it is strictly inside a complete, simple
outline, more than three metres from another building, with a matching number more than
one metre inside. The exception requires room to check the surrounding buildings in the
original tile and at most two labels. A point on the wall, a clipped or shared outline,
a repeated address in one source region, an unverified unit, missing data or conflicting points still
prevent copying. Direct selection of such a building never substitutes its neighbor.

Only when the selection is outside all building outlines can a nearby result be shown.
At any zoom a deliberate right-click or long press checks the original street and gap outlines.
The nearest complete, nonconflicting address point within 500 feet gets a distance label
and a marker. Distance measures straight-line proximity to the source point. This is a
suggestion, independent of the building match. Conflicts or missing details at the same
point suppress that candidate. The search requests the selected zoom-15 tile first, then
only neighboring tiles within the remaining search radius (at most four tiles total).
The viewer retains no address index between selections. Moving the map cancels a pending
lookup. Copy address includes the street line, city, state and ZIP. The street line can
include a verified mobile-home space. For both direct and Nearby results, the park
address with SPC takes priority only when the protected layer ties it to the exact
public point and private-road address. All sources must agree at that point. The map
keeps its original number. Never infer a unit from a shared building or entrance.
Source addresses can be incorrect or outdated. Keep direct and nearby success rates separate.

### Private map additions

The separate private dispatch-maps worker builds an optional, per-DSP set of additions
offline. It installs under the environment's `route-maps/<sha256 of DSP id>/` folder.
Only its installer writes there. It atomically replaces `current.json` after validating
the generation and its tiles. No route processing, geocoding or database lookups for
buildings run in the dashboard.

An optional common layer installs separately under `route-maps/shared/`. The map
requests `/api/dsp/live-routes/map-data/current?window=...` at neighborhood zoom,
on entering a different zoom-10 block, on returning to the tab and every five
minutes while visible. The eight hexadecimal digits identify its column and row.
The installed window includes adjoining blocks and changes version only when its
own content changes. Each authenticated read checks the current generation,
edition and bounds. Without a common installation the DSP's own layer still works.
The browser reuses only the last decoded public street tile between clicks. The overlay requires the installed
public archive version and the displayed street edition to match. Within the bounds,
`map-data/{version}/14/{x}/{y}` serves number labels for the original street tile.
Opening a building requests `map-data/{version}/15/{x}/{y}` for each intersecting
address tile. One response contains a four-byte big-endian length of the public gzip
tile, that tile and the private gzip tile with its corroborating labels. Either may
be empty. This keeps both sources under one authorization and one round trip. The same geometry and conflict checks apply to additions.
Reads require the current DSP view, use no-store and never go through the public tile
endpoint. Without an active generation, the public layers keep working. To withdraw
all additions, install an empty generation. The address switch is off by default.

### Optional map input

An offline operator can provision a private
`route-map-input/<sha256 of DSP id>/<sha256 of station>/enabled` file under
the environment root for an approved source. Nothing provisions it by default.
When Live Routes already receives a route detail, a bounded background writer can
save the latest completed delivery observations by local day and hashed itinerary.
It uses only the task's planned geocode and street address fields. For businesses
and apartments it removes secondary identifiers. For mobile homes it includes
only an explicit space identifier in the address comparison. Each of these new
categories stores a planned point and a fingerprint of the normalized address.
The worker must match the fingerprint to an independent address on that roof.
Fingerprints are sensitive. Unsupported deliveries retain only the pin as a veto.
Install the worker that reads the new three-field rows
before enabling this writer. No new provider read runs for this. A busy or unavailable
writer may miss a provisional observation. No viewer waits for it.
The offline exporter reads closed local days, expires the spool and replaces
provisional input when Routes has a final publication. Keep this directory outside
the web root, restrict it to the service account and remove it on withdrawal.
An administrator must separately authorize export, common publication and retention.

### Building the public archive

Build outside the server and checkout, on a machine with ample temporary disk space. From the
checkout, give the script an output directory on that disk. For all US coverage run

```sh
uv run --python 3.13 features/live_route_data/tooling/house-numbers.py --output /path/to/build
```

- The script reads the [Overture Maps](https://docs.overturemaps.org/attribution/) addresses
  and building footprints for one release (default `2026-12-16.0`, override with `--release`).
  A point must fall inside a single footprint with one distinct street and number. The label
  goes on an interior point. Buildings spanning a processing region boundary are skipped.
  Coverage varies. No street ranges are interpolated. The builder batches up to 64
  regions with at most 100,000 input rows in total. A larger region runs alone.
  Duplicate and ambiguity checks stay local to each region.
- Missing postal cities use the [GeoNames US ZIP data](https://download.geonames.org/export/zip/)
  only for a unique match on ZIP, state and locality. Pass `--geonames /path/to/US.zip` to pin
  the file for a rebuild. GeoNames data is licensed under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).
- To fill regional gaps, run e.g.
  `python3 features/live_route_data/tooling/public-addresses.py washoe --output /path/to/washoe.csv`,
  then add `--supplement /path/to/washoe.csv` to the build. Repeat for each export. Supported
  public point layers are Washoe County, Honolulu, Philadelphia and Allentown. The exporter
  also accepts `--bbox`. Use current, nonoverlapping exports. Check each source's coverage,
  terms and attribution before publishing. The CSV fields are longitude, latitude, number,
  street, city, state, zip and has_unit (1 or 0). Incomplete and unit points block ambiguous
  matches even though their address text is withheld. No external geocoding runs on a click.
- The `inputs-*` directory holds intermediate Parquet files for resuming the same build.
  Allow tens of GB for the national build. Only the final `<version>.pmtiles` goes to the server.
  To rebuild the bundled preview sample, add
  `--bbox -116.43310546875 43.59630591596549 -116.34521484375 43.644025847699496`
  and use the result as `backend/numbers.pmtiles`. The fixture server uses that sample directly.
- For optional public gap coverage, use a pinned set of public OpenFreeMap zoom-14
  street tiles named `x-y.pbf` in one directory. Start from the original archive each time.
  The command below fetches only matching public Overture tile ranges. Alternatively
  replace `--release` with `--buildings /path/to/tiles` for a local set of matching
  zoom-14 Overture tiles. Never construct requests from delivery locations.

  ```sh
  uv run --python 3.13 features/live_route_data/tooling/building-gaps.py \
    --archive /path/to/original.pmtiles --streets /path/to/streets \
    --release 2026-12-16.0 --output /path/to/build
  ```

  The job adds only valid, separated polygons of at least 32 square metres with three
  metres of clearance from the base map and the child tile edge. It removes all
  attributes and adds the `footprint` layer to affected zoom-16 tiles. No second
  tile source or additional pan requests are needed. The result is a new versioned
  file with the original address layer. Budget one additional archive on disk during
  preparation. The public input area limits coverage. Rebuild when the street edition
  changes and verify it before use. Rebuild private references for the new base version.

- Install the complete file under the server root in
  `data/production/house-numbers/` or `data/preview/house-numbers/`. Set
  `DISPATCH_PRODUCTION_HOUSE_NUMBERS_VERSION` or `DISPATCH_DEV_HOUSE_NUMBERS_VERSION`
  to the filename without the extension (first 16 hex digits of SHA-256). Restart the server.
  For an update, install a new file before switching versions. Never overwrite a served
  archive. To roll back, restore the previous setting and restart. Unset it to disable.
  Backups leave these files out, so install one again on a restored server.
- A successful tile has type `application/vnd.mapbox-vector-tile` and is gzip encoded
  unless empty. An unknown version or invalid coordinate gives 404. An unavailable archive
  or a full read pool gives 503. Both errors are uncached.

Number tiles derived from © OpenStreetMap contributors and Overture Maps Foundation,
[Overture sources and credits](https://docs.overturemaps.org/attribution/), available under
the [Open Database License](https://opendatacommons.org/licenses/odbl/1-0/).

### Measuring the map

The platform owner's Map Data page reads an offline survey at
`<environment root>/route-maps/history.sqlite`. No server-side map scan, customer exports,
Cortex reads or daily job starts when someone opens the page. A missing index leaves
coverage empty. Only the local fixture server substitutes labeled examples.

On the machine with approved map extracts, run after the daily publication succeeds.
Use the project's Node version and installed npm packages, Python 3.11+ with uv,
and a private output directory. A scheduled invocation can use the map service's
post-success hook. No timer or transfer is installed by a platform update.

```sh
uv run --python 3.13 features/live_route_data/tooling/map-history.py \
  --archive /path/to/version.pmtiles --streets /path/to/20261220_080001_pt \
  --edition 20261220_080001_pt --areas /path/to/areas.csv \
  --output /path/to/route-maps/history.sqlite
```

- Supply a complete CSV inventory with headers `x,y,state,name`. Each row assigns one
  zoom-14 street tile to one state or DC. The name is the public area and optional ZIP
  to search. Use immutable, dated directories of public `x-y.pbf` tiles. Count border
  cells under their assigned state. Totals describe measured outlines in these cells.
  Neither a national point archive nor one cell per state establishes nationwide coverage.
- The default day is Pacific. Use `--day YYYY-MM-DD` to replay dated inputs in order.
  Each successful day commits once. Missing inputs abort the transaction. Corrections to
  an already recorded date require replay from an earlier backup. Keep the input inventory
  complete. A new area adds buildings without counting them as newly resolved addresses.
- The first run after a survey code change remeasures the inventory once. Later runs
  reuse results if local inputs match. A footprint patch lists changed cells and the
  original archive ID. Older archives and patches over 65,536 cells use per-cell
  content checks instead. The survey caches up to 16 decoded archive directories.
  Run `uv run --python 3.13 features/live_route_data/tooling/benchmark-map.py` with
  the builder's DuckDB spatial extension installed to check synthetic tile equality,
  changed and unchanged days, and rollback without downloading map extracts.
- Only with approval for shared history, supply `--shared /path/to/route-maps/shared`.
  Version and edition must match. Never pass a DSP directory, private packets or a worker
  database. The reader checks that the shared publication is still active. Retire the index
  and applicable backups on withdrawal or deletion, and start a clean baseline. Use a
  fresh index to change scope. No shared number, address text or delivery evidence enters
  the index. Public numbers, public copy text and public geometry are access-controlled.
- SQLite readers see the previous day until commit. Keep the database and its sidecars
  together on local storage. For separate hosts, export a consistent SQLite backup to a
  restricted staging directory, verify it, and atomically publish the closed standalone
  database. Never copy a live WAL database by copying only its main file.
- A survey uses an interior point per outline. Direct requires the same safety checks
  as a Live Routes click, including agreement with a label. A nearby result is never
  direct. Multiple public labels, unsafe points and incomplete data can withhold a match.
  Number presence measures source labels before screen collision handling.
  The comparison counts daily gains and losses on existing shapes and corrections to public
  copy text. A changed outline retires its old shape. Net compares endpoint counts, and
  percentage points compare endpoint rates with each day's own denominator.
- Each compressed tile holds one copy of each outline with dated status changes. Streets
  use the latest measured geometry. Historical street backgrounds, full map archives and
  delivery records are not duplicated daily. The summary exposes the latest 366 publications.
  Storage shows the main file and the latest compressed bytes written separately. Its
  projection is a synthetic benchmark excluding geometry churn, sidecars and backups.
- Lookups are best-effort, anonymous operational totals held in memory since first use.
  A map batches only result categories, timing buckets and the coarse pointer type. Leaving
  a map can drop a pending batch. No address, coordinate, DSP, driver or device identifier
  is recorded in the counters. They reset on restart and never feed survey coverage.

The owner map uses one north-up MapLibre camera with the Live Routes street style.
The country overview needs only an embedded boundary layer and daily totals. Regional
dots use the zoom-8 summaries. Neighborhoods read up to 64 by 64 visible zoom-14 cells
by indexed column ranges. Street detail is limited to 12 visible cells and two
concurrent downloads. The mounted map reuses up to 16 decoded tiles with a 12 MB
uncompressed input budget, separate from the visible frame. The two comparison
halves share the same basemap, geometry and address histories. Panning never
initiates lookups against Live Routes. The local preview never requests the public basemap.
For a measured fixture, an optional `backdrop.sqlite` next to `history.sqlite`
holds offline OpenFreeMap tiles around the samples. The `streets` table uses
a primary key of `(z,x,y)` in XYZ order, with gzip-compressed vector tiles in
`data` at zooms 4–14. The normal dashboard never serves this file. Without
it, a fixture draws the roads from the measured building blocks.

The public search index stores area, ZIP and street prefixes with number ranges
per measured cell. A range is a candidate only. Selecting it checks the complete
public address in the two chosen snapshots before highlighting a unique roof.
Search is bounded to 512 prefix candidates and 12 results. It can miss ambiguous,
differently formatted or unmeasured addresses. No external geocoder is called.
Publish a new survey day to index an earlier measurement database.

The national outline uses the simplified Albers USA [U.S. Atlas state boundaries](https://github.com/topojson/us-atlas)
from the U.S. Census Bureau, converted to the street grid. Follow the map source attribution and usage terms above.
