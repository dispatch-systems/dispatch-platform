# Foundation

What the other parts build on: errors and their codes, configuration, cryptography,
validation and the wire types every API shares, logging, ISO weeks, the times of day a
schedule's rules run at, and how names are shown and sorted.
A logged event carries only the fields it selects, never a raw request.

Today's date where a DSP is comes from `clock::today(zone)`, never the system clock. A test
server takes another day as today with `DISPATCH_FIXTURE_TODAY=YYYY-MM-DD`, which only a
development server with fixture providers accepts, so what a test collects and seeds falls
on the same days whatever the date.

Its `api/` holds the TypeScript every owner's `api/` builds on: `narrow.ts` gives a generated
type's fields the narrower types the backend really sends, and `runtime.ts` holds the
validators' primitives and how the frontend checks a reply.

The operator may set `DISPATCH_BROWSER_CAPACITY` to an integer from 1 through 16. It defaults
to 4 and bounds the browsers at work at once; how many jobs collect at once is a limit of its
own (`core/collection/README.md`). The memory admission check limits launches whatever the
capacity. Choose a higher value only from representative workload measurements; setting capacity
does not change saved schedules or guarantee available memory.
