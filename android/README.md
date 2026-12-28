# Android apps

Dispatch's Android apps, in one Gradle build: each app in a folder of its own, and anything they
come to share in one beside them. Developed on the MacBook, with Android Studio's SDK. CI's
`android` job (`.github/workflows/checks.yml`) runs their unit tests, lint and debug builds when
a change touches this folder, and passes at once for any other.

- `relay/`: **DSP Dispatch: Relay**, the app on a DSP's dispatch phone. It relays the phone's
  texts and pictures to the DSP's Dispatch and sends Dispatch's from the phone's number, as
  [the phones' protocol](../features/communications/api/phone/README.md) has it.

## Building

From this folder, with the SDK at `~/Library/Android/sdk` (`ANDROID_HOME`) and Java 25:

```sh
./gradlew testDevDebugUnitTest lintDevDebug lintProductionRelease assembleDebug  # what CI runs
```

For local development, open this task's emulator through T3, then run from the checkout:

```sh
dispatchdev android doctor
dispatchdev android apps
dispatchdev android prepare --app relay --device emulator-5554
```

`prepare` builds only the selected application's variant, incrementally, and preserves installed
app data, allowing replacement by a lower debug version when switching branches. Gradle supplies
the package and APK paths, so other application modules work too.
It chooses a unique `dev` variant or the app's only debuggable variant; otherwise name one with
`--variant`. Its result identifies the APK, digest, source and device. Run it after app edits;
backend-only work can reuse the installed build. It never opens, resets or controls the emulator.

With `npm run dev` running in the same checkout, Relay can create a demo pairing link:

```sh
dispatchdev android pair --app relay --device emulator-5554 --dsp "Summit Delivery"
```

Open the returned link with the current T3 device session's bound `agent-device` command.
Reuse an existing fixture pairing when possible. Pairing is Relay-specific; other apps need
only `prepare`. T3's device ownership remains authoritative; the CLI lock prevents overlapping
operations by different worktrees, and does not reserve the emulator after a command ends.

Every app's tests run on Gradle's Java through `gradle/capped-jdk`, which caps any file they write
at 1 GB, so a test that writes without end fails on its own write. Their temp folder is the app's
`build/tmp/test-scratch`, emptied before each run, and they stop after 15 minutes. A test
never feeds code that writes to disk an input that never ends; one just past the limit proves it.

## Relay's builds

One app for each server, from the same source and the same commit:

| Build        | App ID                      | Name                    | Pairs with                       |
| ------------ | --------------------------- | ----------------------- | -------------------------------- |
| `dev`        | `com.dspdispatch.relay.dev` | DSP Dispatch: Relay Dev | `https://<code>.<Dev's domain>`  |
| `production` | `com.dspdispatch.relay`     | DSP Dispatch: Relay     | `https://<code>.dspdispatch.com` |

Dev's domain isn't in the repo: CI passes it, as `-Prelay.devDomain`, from the `relay-dev`
environment's `RELAY_DEV_DOMAIN` variable, and refuses to build Dev's app without it. A build
without it pairs with no DSP, and a debug build with the development server alone.

Each version reaches Dev first, to test; Production serves it only once a release includes it.
A debug build adds `.debug` to its app ID, so it installs beside the signed app, never in its
place. App IDs never change once phones have the app.

## Signing

Release builds are signed in CI alone, each with its server's key, kept as secrets of a GitHub
environment and never in the repo: `relay-dev` holds the Dev key, for `main` and
`release-checks/v*`, and `relay-production` the Production key, for `release-checks/v*` alone.
Each has `RELAY_KEYSTORE` (the PKCS12 keystore in base64), `RELAY_KEYSTORE_PASSWORD`,
`RELAY_KEY_ALIAS` and `RELAY_KEY_PASSWORD`. A copy of each key is in the owner's password manager:
a phone only updates to an APK signed with the key it was installed with. Gradle signs a release
build when `RELAY_KEYSTORE_FILE` names the keystore, with the other three beside it; without it, a
release builds unsigned.

## Versions

A build's version comes from the build, never the source:
`./gradlew -Prelay.versionCode=<n> -Prelay.versionName=<name> …`. Without them it's versionCode 1,
named `0.0.0-local`, clearly no release.

- `versionCode`: the commit count of the built commit on `main` (`git rev-list --count HEAD`), the
  same for its Dev and Production builds, higher with each commit.
- Production's name: the app version, three numbers from `0.0.1`, which goes up only with a
  release that changes the app: its next patch, or more with the release's `--bump`. A release
  without app changes carries the last released app unchanged.
- Dev's name: `<next app version>-dev.<versionCode>`, as `0.0.2-dev.1372`, the next app version
  being the last released one's next patch, `0.0.1` before any.

## Releases

CI builds and signs both apps (`.github/workflows/checks.yml`, with `tooling/ci/relay.py`):

- **Each commit of `main`:** `relay-dev` builds Dev's app (the `dev` flavor's release build),
  signed with the Dev key. It builds again for each commit that changes `android/`, a revert
  too, and when the next app version or the key changes; otherwise the signed APK of the same
  inputs comes from the Actions cache, while it still holds it, so a change elsewhere rarely waits
  on Gradle. `build` packs it in the runtime package, which Dev installs as it does each commit
  of `main`, beside the Production APK GitHub's latest release carries, byte for byte, checked
  against its entry and GitHub's digest of it (`relay.py carry`); none before any release
  carried one.
- **A release without app changes:** ships `main`'s build of its commit, which Production
  installs.
- **A release with a new app:** the release command dispatches the checks for its commit on its
  branch `release-checks/v<version>`, with `relay-version`, the app version it releases.
  `relay-production` builds Production's app at that commit, named that version and signed with
  the Production key, `build` packs it beside Dev's, and the release ships that run's package.
- **A PR:** only the debug builds (`android`), unsigned, and no app packed.

`dispatchdev build` packs the builds of the folder `DISPATCH_RELAY_APPS` names, each entry
(`dev.json`, `production.json`) beside its APK, checking each APK against its entry, in the
runtime's `dashboard/relay/` with `relay.json`, the entries together. Without the variable, no app
is packed, as for `npm run dev`. Each server hands out its own build, the Dev build on Dev, at
every DSP's address ([Communications](../features/communications/README.md#dispatch-phones)),
never the other's.

```json
{
  "dev": {
    "version": "0.0.2-dev.1372",
    "versionCode": 1372,
    "commit": "<40 hex>",
    "asset": "dsp-dispatch-relay-0.0.2-dev.1372.apk",
    "sha256": "<64 hex>",
    "size": 18350112
  },
  "production": {
    "version": "0.0.1",
    "versionCode": 1369,
    "commit": "<40 hex>",
    "asset": "dsp-dispatch-relay-0.0.1.apk",
    "sha256": "<64 hex>",
    "size": 18350112
  }
}
```

- `version` and `versionCode` as [above](#versions); `commit`: the commit it was built from.
- `asset`: its APK's file name, `dsp-dispatch-relay-<version>.apk`; `sha256`: its SHA-256 in
  lowercase hex; `size`: its size in bytes, at most 200 MiB.
- `production` only once an app was released: the last released one, or a release's new one.

The format's fixture is `tooling/cli/src/build/relay/relay.json`.

### What the release command does

The release command (`ops/host-manager/src/release/`, the app's part in `relay.rs`) carries the
app into each release:

- **The last released app:** the `production` entry of the `relay.json` attached to GitHub's
  latest release (`releases/latest`), which Production installs and `relay.py` reads, whatever
  the highest version is; without one, none was released.
- **Its version:** the app changed when `git diff <production.commit> <commit> -- android` isn't
  empty once Markdown is left out (no build reads it, so phones aren't sent an update for it), or
  none was released and `android/` exists. Then `relay-version` is the last released
  app version's next patch (or more, with the release's `--bump`), `0.0.1` first; otherwise it's
  empty and the release carries the last released app. It's decided once for the release's
  commit and kept in the release's journal, so a rerun asks for the same, and refused at or
  below the last released version. Just before publishing, it's checked again against the last
  released app, which a release published meanwhile may have changed: a new version must still
  be above it, and a carried app still exactly it.
- **Its build:** with `relay-version` empty, `main`'s own build of the commit, while it carries
  exactly the last released app, is the very build Dev runs, and `main`'s run began within the
  day, so its dependencies' audit still stands. Otherwise the release runs
  `gh workflow run checks.yml --ref release-checks/v<version> -f relay-version=<X.Y.Z or empty>`
  and ships that run's package. Once `main`'s push run of the commit passed, it adds
  `-f tested-run=<that run's id>`: the release's run skips the suites that tested the commit's
  source there, and still builds the apps, packs, checks and smoke-tests the package. The
  package's `production` entry must be the new version, built at the release's commit, or when
  carrying, exactly the last release's entry, with its APK as the entry names it.
- **When it publishes:** the release prepares, smoke-tests and drafts `main`'s build while
  `main`'s browser suite still tests it, and publishes only once that whole run passed and still
  holds the very build it prepared. A run that fails stops it: rerun its failed jobs, then the
  release.
- **Dev:** the release needs Dev serving its commit before it prepares, by the commit Dev's
  health reports.
- **The record:** once an app exists, each published release attaches its package's
  `dashboard/relay/relay.json` and Production's APK, its `asset`, which the next builds of
  `main` and of releases read (`relay.py carry`, and `relay.py version` for Dev's name). Both
  are checked against the runtime's manifest, outside `SHA256SUMS`, which keeps to the runtime
  Production's updater installs.
- **Release notes:** generated notes start with the app's version when the release carries a new
  one.

## Updates

Each outbox wait tells the app the version its DSP hands out, and one above its own updates the
app on its own, showing nothing, once Android lets it install (Set up's Install updates): it
downloads it from the DSP, checks its size and SHA-256 against the DSP's details and that it's the
same app signed with the same key, waits until no text is mid-send, and installs it with Android's
`PackageInstaller`, sending held back until Android says something of it, for five minutes at most.
On Android 12+ it asks to install with no one confirming, which Android allows an app updating
itself (`UPDATE_PACKAGES_WITHOUT_USER_ACTION`); Android decides each time. Wherever it asks anyway,
as before Android 12 or under its own rules, sending goes on, and a notification asks the person to
update, which opens the app to Android's confirmation, shown at once while the app is open; it goes
once the update installs or the DSP no longer hands it out. A try that doesn't install is tried
again later each time at its version, 1, 3, 12, then every 24 hours, or at once from the
notification, from the APK it downloaded, kept for it once it was the size and SHA-256 the DSP
gave. One at an APK that isn't this app is tried only once the DSP hands out another version. The relay starts again once it's replaced.
