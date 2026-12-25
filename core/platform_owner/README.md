# Platform owner

The platform owner's dashboard: DSPs with their feature switches and the eye that hides one
from a DSP's members, New Clients, Diagnostics, mail, the audit
log and the owner's own Settings page. The Agents page is the MCP's, in `mcp/`. It shows what features and collectors
contribute (switches, collection labels, audit wording) from the generated
catalog and their manifests' slots, and never names one.

## New Clients

The requests for a demo the public site's form sends (`backend/demo_requests.rs`), which the
platform owners are emailed and keep track of: New, Contacted, Demo booked, Signed up or Not a
fit, as an inbox or a board, and write back and forth with whoever asked. The count beside the
page's name is those that wait on the owner: still New, or answered since the owner last read
them.

The site sends each to `POST /demo-requests` at the platform owner's address, as JSON (`id`, its
own ID for the request, `name`, `email`, `dsp` and `message`), with `x-dispatch-timestamp`, the
time in seconds, and `x-dispatch-signature`, `v1=` and the hex HMAC-SHA256 of
`v1:<timestamp>:<body>` under the secret the two share: `DEMO_REQUESTS_SECRET`, at least 32
characters, under `DISPATCH_DEV_` on Dev and its previews or `DISPATCH_PRODUCTION_` on
Production. A request signed more than five minutes ago is refused, one sent again under the
same `id` is kept once, and at most 120 are kept in an hour. With no secret set the address
answers as if it weren't there, except with fixture providers, where a fixed one
(`FIXTURE_SECRET`) signs the tests' requests.

An open request is its conversation: what they asked, then every reply of an owner's and every
answer of theirs, the oldest first. A reply is emailed from the address `DEMO_REPLIES_ADDRESS`
names, under the same prefix as the secret, and asks to be answered at that address with the
request's own token after a `+` (`contact+<token>@…`). It comes from the owner who wrote it by
their first name and the first letter of their last, at the product (`Morgan R at DSPDispatch`):
the first name alone for an account with no last name, and `DSPDispatch` for one with no first
name or a name the Worker wouldn't send. It is the reply as written, above Dispatch's mark, `DSPDispatch` and a link to `https://dspdispatch.com`, as HTML
(`templates::letter`) with a plain-text alternative that holds the same; the conversation keeps
only what the owner wrote. The box takes 5,000 characters, counted as JavaScript counts them,
and the server refuses a longer reply as too long (`demo_reply_too_long`). Whatever it is
written in, with its letterhead it fits in the 80 KiB the Worker reads (`MESSAGE_MOST_BYTES`,
which says why), and a message that wouldn't is never queued. With no address
set, or email off, the page has no box to reply in and links to the owner's mail app instead.
The mail Worker (`services/cloudflare-mail/`) sends it, from the name the platform gives
(`fromName`, at most 100 characters on one line, or `DSPDispatch` where it gives none), and is where the mail service delivers
what arrives at that address. An answer it passes on to `POST /demo-replies`, as JSON (`token`,
`from`, `text`, `key`, `messageId` and `attachments`, a count), signed as the site signs a
request but under answers' own secret: `DEMO_REPLIES_SECRET`, at least 32 characters, under the
same prefix, which the Worker holds as `REPLIES_SECRET`, apart from the token the platform sends
mail through it with. With none set the address answers as if it weren't there, as
`/demo-requests` does, and a Worker with none offers no answer. A Worker with a replies address
is deployed only with that secret, which the configuration `npm run mail:configure` writes for one requires; one without
needs none. `key` is what the
email is known by, its own ID or, without one, a digest of it: an answer is kept once by it,
however often it is offered, and the Worker offers one three times to a platform it can't
reach. A reply names the answer it follows (`In-Reply-To` and `References`) only by an ID of the
standard form the Worker sends (`email_id`), and goes without one after an answer with any
other. An answer is kept without the email it quotes, at most 240 in an hour, and no one is
emailed about it. A file that came with one is counted and not kept. Every email to a reply
address, an answer the platform took as well as everything else, the Worker then forwards as
it came, files included, to whoever reads the replies address (`REPLIES_FORWARD_TO`). A reply
written from that inbox goes to whoever asked directly, and is not in the conversation. A
forward that fails fails the email's delivery, an answer's too, since the forward is the only
whole copy of it: its sender learns of it, and an answer sent again is kept once. With no one
to forward to, an answer the platform took is done and any other email is rejected.

It stores, in the platform's database, `demo_requests`: who asked, their address, their DSP's
name, what they wrote, when, where the owner stands with it, the token of its reply address and
whether an answer is unread; `demo_messages`, its conversation: each reply and answer, who
wrote it, when, and how sending a reply went; and `demo_notices`, which of the outbox's emails
are the owners' notices about it. A request the owner deletes is emptied of all that. Its
conversation goes with it, and every email about it the outbox holds, a reply or a notice, sent
or still to be: a trigger on the request being marked deleted does that, so the release before
this one deletes a request whole too. Its row stays, with when it was deleted, under the site's
`id` for it, so the site sending that one again doesn't bring it back.

## What's broken

One look a minute (`backend/troubles.rs`), a pass of the scheduler's upkeep, the first five
minutes after the server starts, finds what is broken now and keeps it in the platform's
database (`troubles`): the DSPs page lists each DSP's under its status, Diagnostics lists those
that aren't a collection's under Needs attention, and the platform owners are emailed of each
once, as the next look still finds it, 40 in an email at most. The email is tried until it goes,
as what broke may be what mail goes by. No one else is told or can read it
(`GET /api/platform/troubles`).

- **The server's own:** the requests it answered with a 500 in the last hour, counted in memory
  (`core/server/backend/faults.rs`), never one refused as busy; storage with under 15 GiB free;
  and the backup of its own data, once the last two both failed, as one that fails is tried again
  within the hour.
- **A DSP's collecting** (`core/collection/backend/troubles.rs`), of a connection that has worked
  and is still on: its connection in error with nothing of its service queued or running; a
  collection whose last run failed; a schedule's run due more than 30 minutes ago that hasn't
  started, queued or not; and a live reader whose reads have failed for 30 minutes. A failure
  still to be tried again isn't one, nor is a sign-in under way, nor a schedule that's off. What
  failed along with its connection is the connection's alone.
- **A feature's own**, through its manifest's `troubles` slot, such as a dispatch phone offline.

Only an active DSP's, with its feature on, count. One that ends is kept 12 hours more: back
sooner, it's listed again and not emailed again, across a restart too. A look writes only what
changed, and a deleted DSP takes its own with it.
