# Tenancy

DSPs, roles and permission checks, the feature switches, audit recording and the session's DSP
view. Screens and routes check permissions, never features: a permission exists only while its
feature is on. Every feature is mandatory, which every DSP has, or optional, off for every DSP
until the platform owner switches it on. Switching one off removes its pages, permissions and
automation for that DSP and deletes nothing it stored. One made optional later stays on, once,
for every DSP that had it, and one whose default changes stays as each DSP read it. A development or preview DSP's demo has every feature on but those
that read a provider live (`live_readers`), so nothing reads a provider for it unasked until a
preview or a test switches one on. Whether a DSP has a feature is `feature_enabled`, and when it came
on, `feature_on_since`: none while it's off, and never before it came on, as hiding or showing
it counts as later.

`catalog` builds the catalog and checks its permission and capability rules. `switches::plan`
plans raw switches and ordered transitions without storage; `switches` reads, plans, writes,
audits and wakes live readers in the same transaction. `switches::switching` is the whole
operation the platform owner's page asks for: that switch, then the jobs, live collection and
browsers it stops and the schedules it starts again. `visibility` keeps member visibility
and beta permissions together. The platform-owner API adapts these domain outcomes to its
response records and owns the diagnostic report. The shared `Visibility` enum retains its
existing platform-owner API reexport and generated TypeScript path.

A page's parts switch on their own inside it: its tabs, and any other part a feature declares
as a sub-feature, each with the permissions it owns, which exist while it and its page are on.
Only a mandatory feature's parts may be mandatory, and an optional part starts off: switching
its page on brings only its first tab, which it needs to show. A part may need a connection of
its own; switched off, a page keeps its parts as they were, and they come back with it.

The platform owner can also hide an optional feature or part from a DSP: its members, owners
included, lose its pages, tabs and permissions as if it were off, while everything it runs
keeps running and it stays switched on. A hidden page hides its parts. What every DSP has, and
a connection, are never hidden. A platform owner opens a DSP as the Platform Owner, with its
owners' permissions and the hidden features too, or through any of its roles, which see what
that role's members see. Agent keys and connected apps are the platform owner's own, so they
read a hidden feature as well.
A permission grants everything it implies, however many steps away; one declared `under`
another grants it too and sits under it on the role sheet. Every permission starts off in
every role: the DSP's owner turns them on, and owners hold them all. A DSP's roles and
memberships are its own, in its database beside its people's accounts; the platform owner opens
any DSP without one.

A member arranges a DSP's sidebar for themselves: the order of its pages and which are hidden,
by page id, kept as their preference `shell.sidebar` (Accounts' member preferences). The
dashboard knows the pages, so any id is kept: one it no longer lists keeps its place, and the
page a DSP opens on and Settings stay first and last whatever is kept.

A DSP's short code names its address: 2 to 16 letters and digits, kept in lowercase in `dsps`
and as its abbreviation in its profile, which collectors give Amazon as the DSP's code. No two
DSPs share one, and none is a name kept for the platform's own addresses. Its first owner
chooses it on the invite page; after that only the platform owner changes it, which moves the
DSP to the new address. A DSP set up before short codes takes its abbreviation as its code at
startup, when that is one and is free; any other waits for the platform owner to give it one.

A DSP's custom ID owns its custom features: the features in `features/custom/<id>/`, whose
switches, permissions, routes, tables, settings and code it alone has. It is apart from the short
code, so the public repository never names the DSP: 8 random lowercase letters and digits, the
first a letter, given to each DSP as it is made (and to each DSP there was when IDs came in), kept
in `dsps`, and no two DSPs share one. In Production it never changes, and nobody sets it; the
DSP's page shows it. Off Production a DSP may take a known one (`set_custom_id`, also
`POST /api/platform/dsps/{id}/custom-id` with no screen of its own): the demo DSPs and tests do,
and a Dev DSP takes the ID of the Production DSP it stands in for, so its custom features show
there. A custom feature answers only at the address of the DSP whose custom ID owns it, and its
code reaches only that DSP's members. While a custom feature belongs to the ID a DSP has, it isn't
changed (`custom_feature_transfer_required`); its short code may change freely. A deletion keeps
it until it ends, as it keeps the code.

The platform owner deletes a disabled DSP for good, never the permanent one, by typing its name
(`deletion`). The DSP is held for its delete from the first check that it can go until the
delete ends, so it isn't enabled meanwhile (`dsp_deleting`), and one that stops short of its rows
stays disabled. What it connected outside Dispatch is given back first, best effort, as each
feature declares (`deleting`); then one transaction deletes every row of it in the platform's
database, each feature's and the agents' with core's, frees its short code and notes the delete
in `dsp_deletions`; then its jobs, the mail development captured for it and its folder go,
and the note with them. A delete the server stopped partway through is finished by the next
upkeep pass, as it starts too. A DSP's folder is made only as it's provisioned, and nothing is
made in it once its delete moves it (`db::retire`), so nothing makes it again once it's gone,
even what began writing in it before; and what's written of it elsewhere after, as its
readers' records, agents' calls, a browser's sign-in lease or captured mail, finds it gone in
the same turn and is never written. What another DSP holds of the people they shared, or who once belonged there,
stays: their accounts, its log of them, and the invitations they sent there.
