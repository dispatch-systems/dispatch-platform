# Live Route Data

How far along a DSP's routes are today, read from Cortex as often as it sets, on its days and
inside its window, and kept as live route data through Routes, which keeps it and offers it to
other features (`live_route_data`, Routes' `LiveRouteData`). As the window ends, the day is
collected whole into historical route data if the DSP chose so, by a job as a Routes schedule's, and
live route data is emptied once it is. Until then, or left out, it stays in live route data until
the next day's first read empties it. It reads within the server through core's live readers
(`core/collection/backend/readers/`), never as jobs.

- **Switch:** `live_route_data` ("Live Routes"), off for every DSP until the platform owner switches it on. It needs
  a route source (Cortex), which switches on with it. A development or preview DSP's demo leaves it
  off, as it reads a provider: switch it on to try it, with a station and Cortex connected. In
  fixture mode each read is Cortex's fixture day, its two drivers each on a work phone of their
  own. It depends on Routes, which keeps what it reads, and on
  Cortex, which it reads.
- The independent `live_route_data.map` ("Maps") switch adds the Live Routes map page. Its `live_route_data.view`
  permission ("View Maps") lets a member see the map. The separate `live_route_data.manage` permission ("Manage Live Routes") is
  for settings. Neither grants the other. Only owners hold them until a role grants them.
- **Settings:** `live_route_data.collection`, "Collection", on its own page of Settings (Settings,
  Features, Live Route Data: `?tab=live-route-data`), behind `live_route_data.manage`
  (`backend/settings.rs`). `days`, the days of the week it reads on, every day by default; `start`
  and `stop`, times where the DSP is, from 08:00 until 21:00 by default; `every`, how often it
  reads, in minutes: 0.5, 1, 2 or 5, 1 by default, as is one offered before and no longer; and
  `save_to_history`, a toggle, on by default. A save with no day is refused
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
- **A day:** its first read empties live route data of the day before (`clear_live`) before
  it is kept (`keep_live`). Each read after is kept in place. Once the window ends, the day's
  standard collection is queued if `save_to_history` is on (`collect_live_day`), once, even after
  the server was down, and live route data is emptied as that job's read is published. One that
  can't be queued, as while the DSP's queue is full, fails the stop, which is asked again a minute
  later. A day whose job fails, or with `save_to_history` off, stays in live route data until the
  next day starts. A stopped day reads no more, even with its Stop moved later: the next day starts
  afresh. A restart inside the window goes on with the day as it was, emptying nothing.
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
- **Data:** none of its own: live route data and historical route data are Routes'.
- No extra upkeep or environment settings.

## Live Routes

Both reads require `live_route_data.view` on the selected DSP. Responses are never cached by
the dashboard read cache or browser.

- `GET /api/dsp/live-routes` returns the latest kept list with its update time, the DSP's
  timezone and the effective read interval in seconds. The live reader shares one projection
  in memory while the map switch is on. It reads no extra lists for viewers. A position comes
  only from a matching transporter's valid `lastLocation` on this poll. No position means no
  marker. The pace difference is stops completed minus planned when both counts are available.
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
  Waiting and reading together have a twelve-second limit. Throttling slows the account's reads.
  A person challenge leaves the connection to its owner as on a list read. No browser opens for a
  selection.
- `GET /api/dsp/live-routes/{id}/stops/{stop}` returns tote bags, customer notes and access codes
  for one stop on an opened route via Cortex's `POST /operations/execution/api/tasks/trDetails`.
  Captured totes and notes live in a bounded, interned in-memory shift cache (`RwLock`) shared
  across viewers for the day; once a tote label is captured before delivery it stays sticky for
  the shift even after Cortex clears `bagName` upon delivery, and resets on a new day or
  connection change. While the map switch is on and the account gate is unthrottled, active routes
  are snapshotted at most once per shift in the background so delivered stops retain their tote
  history without polling.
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
The public tiles contain numbers and positions only. No Dispatch account, route, stop or
driver goes into either layer. Going without the archive, an uncovered street or a failed tile leaves
the OpenFreeMap labels available.

Right-click or long-press a building at street level to copy its address. The map loads the
original zoom-14 outline, then just the intersecting number and address tiles. Address points
are at zoom 15 in the same archive. Only the authenticated Live Routes map endpoint
(`/api/dsp/live-routes/addresses/{version}/{x}/{y}`, no-store) reads that layer.
A number from either map source suffices if every label in the building agrees. A point within
one metre of a wall, a clipped or shared outline, repeated address in one source region, unit,
missing field or conflicting point prevents copying. The lookup never snaps to a neighbor.
The match uses public datasets, which can include incorrect or outdated address information.

Build outside the server and checkout, on a machine with ample temporary disk space. From the
checkout, give the script an output directory on that disk. For all US coverage run

```sh
uv run --python 3.13 features/live_route_data/tooling/house-numbers.py --output /path/to/build
```

- The script reads the [Overture Maps](https://docs.overturemaps.org/attribution/) addresses
  and building footprints for one release (default `2026-12-16.0`, override with `--release`).
  A point must fall inside a single footprint with one distinct street and number. The label
  goes on an interior point. Buildings spanning a processing region boundary are skipped.
  Coverage varies. No street ranges are interpolated.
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
- Install the complete file under the server root in
  `data/production/house-numbers/` or `data/preview/house-numbers/`. Set
  `DISPATCH_PRODUCTION_HOUSE_NUMBERS_VERSION` or `DISPATCH_DEV_HOUSE_NUMBERS_VERSION`
  to the filename without the extension (first 16 hex digits of SHA-256). Restart the server.
  For an update, install a new file before switching versions. Never overwrite a served
  archive. To roll back, restore the previous setting and restart. Unset it to disable.
- A successful tile has type `application/vnd.mapbox-vector-tile` and is gzip encoded
  unless empty. An unknown version or invalid coordinate gives 404. An unavailable archive
  or a full read pool gives 503. Both errors are uncached.

Number tiles derived from © OpenStreetMap contributors and Overture Maps Foundation,
[Overture sources and credits](https://docs.overturemaps.org/attribution/), available under
the [Open Database License](https://opendatacommons.org/licenses/odbl/1-0/).
