# Accounts

Users, sessions, passwords, passkeys, authenticator apps and recovery codes; invitations, DSP
onboarding and member profiles; their emails and their screens. Both Settings pages show its
Profile, Security and Theme panels, each the member's own, from `frontend/settings/sections.ts`:
a DSP's as the custom sections it declares, the platform owner's as its tabs.

Operators can mint a 15-minute, read-only dashboard observation credential using existing
local/SSH access. It is separate from password sessions, bound to the environment and current
owner account version, and cannot perform writes. See
[Agent browser access](../../ops/agent-browser-access.md) for issuance and browser use.

It serves the public pages an invitation links to, reading and accepting it. A feature invites
through `Store::invite`, as Team does: the platform owner always may, and a member only holding
the one permission a feature marks `.invites()`; without one, only the platform owner invites.
A DSP's onboarding asks for its details only when a feature fills the `dspSetup` slot, naming
who may save them and the route that does, as Settings does.
`frontend/README.md` holds the signed-out screens' rules.

Every DSP keeps its own people in its own database, its directory: their accounts, roles and
memberships, sign-ins, two-factor and passkeys, password resets and invitations, in tables that
match the platform's. The platform's directory keeps its owners' alone. So one address may hold
an account in several DSPs, each with its own password, and changing one never touches another.
`Store::directory` opens the one an account lives in, and an `Auth`'s `scope` names its DSP.
An invitation's token says nothing of its DSP, so the platform keeps which DSP each is for in
`invitation_routes`. It also still holds rows of the people of each DSP set up before v0.0.29,
which nobody signs in with and which go as the DSP is deleted (`directories.rs`);
[storage kept for a rollback](../../ops/rollback-storage.md) lists them, with the oldest backup
a restore takes. A change written to a DSP's directory and the platform's, such as one and its
audit event, runs in `Store::across`, so the two commit together.

A session belongs to the address it was made at, as its cookie does, and is kept in that
address's directory: a platform owner signs in at the admin's alone, where every DSP is theirs
to open, one of a DSP's people at its address alone, where that DSP is the only one, and nobody
at the invite page. Anywhere else a right password reads as a wrong one, and a session reads as
signed out. Failed passwords count against the account in its own directory. The audit log keeps
each wrong password for an account, the lockout its own limit makes once a window, each second
factor refused, and each reset link asked for; nothing for an address with no account. Each is
written before its answer, and every refused sign-in answers no sooner than 300 ms and a moment
at random, as a forgotten password's does, so a refusal for an account takes as long as one for
an address with none. A lockout is noted by the first refusal of its window, which marks the
window's count past the limit. A password reset's
link goes back to the address it was asked at, and a passkey belongs to the address it was made
at. An invitation's link opens at its DSP's address, the one its email names, and at the invite
page, which it names while the DSP has no short code, and nowhere else. There a DSP's first
owner sets the DSP up, short code included, as they accept, unless the platform owner already
gave it one, and is then sent to Sign In at the DSP's address.

Each member keeps their own preferences in each DSP, as how they arranged its sidebar: what
the `preferences` slot declares, core's and each feature's, in the DSP's database
(`member_preferences`), a row for each they saved. Nothing is kept until they save, so a default
changed later reaches everyone who never did. Each comes with their view of the DSP
(`DspView.preferences`) and is saved by `POST /api/dsp/preferences/{id}` with the revision it
was made from: a save made from an older one is answered with what is kept instead, and the
dashboard makes its changes again on that (`runtime/preference-store.ts`), so two screens never
replace each other's. A value is kept only of its declared shape; one kept at an earlier
version reads through each upgrade since, and one this release can't read, as one a newer
release kept, is sent as none and only cleared, never replaced. Saving none clears it back to
its default, keeping its row without a value so no revision is made twice. Pending changes stay
with the session that made them. Theirs alone and that DSP's alone, not audited, expiring no view, and deleted with
their account.

A request in a DSP carries two people, the same one unless core says otherwise: the session's
(`Context.auth`), who is signed in, which only core reads; and who is acting (`Context.acting`,
`actor()` for their id, `DspView.acting` in a page), whose name what they do there carries and
whose own what they keep there is. A feature names only the second (`app/tests/rules/acting.test.ts`).

A DSP never learns a platform owner's name: acting there, they are Platform support
(`PublicUser::as_support`), on whatever they write, send or invite.

The session's account and who is acting are two accounts in one case, a platform owner's link (`backend/links.rs`, the platform's
`account_links`). A platform owner may link their account to the one they have at one DSP as
one of its people, proved theirs as signing in to it is: its email and password, a wrong one
counted and noted as one tried signing in, and its authenticator app's code where it has one.
An account with a passkey and no app can't be linked, as a passkey answers only at its DSP's
own address. Inside that DSP they then act as that person, with the access a platform owner
has: what they do there is logged and shown as that person's, and what a member keeps there
(their settings, what they have read, their scores) is that person's; the DSP's team sees them
online, and a collection they start or an invitation they send stands on a platform owner's
access while they are linked, as it keeps which platform owner asked (`Context::asker`); what
the person asks for signed in to the DSP themselves stands on their own role. Opening it is logged as that person's visit, marked as the
platform owner's access (`dsp.linked_view_opened`), which, as any platform owner's visit, only
the platform's log lists. Every other DSP knows them as before, and so does the linked one for
a session an operator issued, an agent's or one that only reads. A platform owner has at most
one link and an account is at most one platform owner's; removing the account or deleting its
DSP ends it, and so does Unlink, in the platform owner's Settings. Making and ending one asks
for a recent sign-in, as the account's other security changes do, and each is in the platform's
log alone. A view opened before a link was made or ended is stale, as its token covers who is
acting.

Work done for someone without a request of theirs, such as telling them of something new, asks
`Store::may` whether they would hold a permission at a DSP now, signed in at the address they
used: their account active and admitted in that address's directory, and their access built as a
session of theirs acting there has it, the DSP's features as shown to them and the DSP active.
At the platform's address, the DSP's person a platform owner is linked to is asked through that
platform owner's account, and the platform owner is no longer asked as themselves there.
