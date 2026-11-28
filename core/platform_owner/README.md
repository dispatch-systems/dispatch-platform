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
answer of theirs, the oldest first. A reply is emailed as plain text from the address
`DEMO_REPLIES_ADDRESS` names, under the same prefix as the secret, and asks to be answered at
that address with the request's own token after a `+` (`contact+<token>@…`). With no address
set, or email off, the page has no box to reply in and links to the owner's mail app instead.
The mail Worker (`services/cloudflare-mail/`) sends it, and is where the mail service delivers
what arrives at that address. An answer it passes on to `POST /demo-replies`, as JSON (`token`,
`from`, `text`, `messageId` and `attachments`, a count), signed as the site signs a request but
under the token the platform sends mail through the Worker with. Everything else, and an answer
the platform doesn't take, the Worker forwards to whoever reads the address. An answer is kept
once by its email's ID, without the email it quotes, at most 240 in an hour, and the owners are
emailed it. A file that came with one is counted and not kept.

It stores, in the platform's database, `demo_requests`: who asked, their address, their DSP's
name, what they wrote, when, where the owner stands with it, the token of its reply address and
whether an answer is unread; and `demo_messages`, its conversation: each reply and answer, who
wrote it, when, and how sending a reply went. A request the owner deletes is emptied of all
that, its conversation and any reply still waiting to be sent with it; its row stays, with when
it was deleted, under the site's `id` for it, so the site sending that one again doesn't bring
it back.
