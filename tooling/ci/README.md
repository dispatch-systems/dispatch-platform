# CI tooling

`.github/workflows/checks.yml` is the whole pipeline. It runs every suite a PR's change can
reach on the PR, and every suite again on each push to `main`, on the squash commit the PR
became. `platform` is the one required check: a PR can merge once it passes. `tooling/ci/checks.ts` runs one of its jobs by name, or
locally the whole suite in sequence:

| Job              | `npm run check:ci -- …`                    | What it proves                                                                            |
| ---------------- | ------------------------------------------ | ----------------------------------------------------------------------------------------- |
| build            | `build [--debug]`                          | The runtime packages: the backend and worker, a PR's the debug ones, and the dashboard.   |
| checks           | `checks`                                   | Source privacy/secrets, types, formatting, the linter and dashboard logic.                |
| browser ×6       | `browser <n>/6 [spec]`                     | The browser suite against the packaged runtime.                                           |
| smoke            | `smoke`                                    | The package's manifest, build paths, budgets, commit and inventory; it starts and serves. |
| core-lint        | `core lint`                                | Rust formatting, lints and compile-only operator probes.                                  |
| core             | `core tests unit`                          | The Rust tests inside the crates, through nextest (`nextest.py`), and the doctests.       |
| core-integration | `core tests integration`                   | The Rust tests in the crates' `[[test]]` programs, through nextest.                       |
| debug            |                                            | The debug backend and worker, built once for api and the collectors.                      |
| api ×2           | `api <n>/2`                                | The API tests, and in the first shard the Python tooling tests and `npm-audit.py`.        |
| scaffold-lint    | `scaffold lint`                            | What every generator writes builds, lints and keeps the rules.                            |
| scaffold         | `scaffold tests`                           | What every generator writes passes its Rust tests and its agent tools' tests.             |
| collectors ×6    | `npm run test:browseros -- --shard <name>` | The native collectors with a real browser.                                                |
| collectors-host  | `npm run test:browseros -- --shard host`   | The Rust probe of that browser's isolation on the runner.                                 |
| android          |                                            | The Android apps' unit tests, lint and debug builds, when the change touches them.        |
| rust-advisories  |                                            | `cargo audit`, denying every warning but those `cargo-audit.py` allows.                   |
| relay-dev        |                                            | Outside a PR, Dev's relay app, signed, for the build to pack (`relay.py`).                |
| relay-production |                                            | In a release's run that names its app version, Production's relay app, signed.            |
| tools            |                                            | The CI and host tools and the assessment fixture, built where their cache lacks them.     |
| changes          |                                            | Which suites the change can reach (`changes.py`).                                         |
| publish          |                                            | Outside a PR, publishes the package once every suite but the browser one passed.          |
| platform         |                                            | The gate: the one required check.                                                         |

On a PR, `changes.py` skips a suite when every file the change touches is of a kind it never
reads: the Android apps, Markdown outside `services/`, or, for core and the collectors, a
`frontend/` folder's code but the owners' manifests, and for core alone, any other TypeScript or
CSS but the generated API bindings and CI's own scripts; the Android apps' job runs only for them and
for CI's own files, on a push to `main` too. Anything it can't read runs every suite. core,
core-integration, scaffold and their -lint jobs, the longest, decide for themselves instead of
waiting for it, and pass without running when not needed; the gate accepts any other suite skipped only where
`changes` said so, and its summary names each job's result and what the change touched.

The `debug` job builds the debug backend and worker when `changes` finds the change reaches
what they compile from, and saves them for api and the collectors to restore through
`dispatchdev build`'s exact-input cache. Otherwise `debug` skips, and they restore the build
`main`'s own run saved, without waiting for one. The `collectors-host` job, which also compiles
its probe, restores Cargo's dependency cache too.

The Rust tests run as two jobs, each compiling only the test programs it runs: `core` those
inside the crates' libraries and executables (`--lib --bins`), `core-integration` their
`[[test]]` programs (`--test '*'`). Both select every crate, so each crate compiles with the
features a run of them all gives it; `npm run check:ci -- core tests` runs both at once. The API
tests run as two shards, which Node deals the files between (`--test-shard`).

A PR's package carries those debug executables (`build --debug`), not the release ones: they
compile in a fifth of the time, and the package only feeds the PR's browser and smoke tests,
which `main`'s run of the merged commit repeats on the release build Dev installs. The build job
restores them when the PR's earlier run or `main` saved a build of the same Rust inputs, and
otherwise compiles them itself, beside the `debug` job rather than after it, so the browser
suite starts sooner. Only `main`'s runs, a dispatched run and a release's compile the release
executables.

The gate passes only when every job passed, the relay apps' builds wherever they ran. `smoke`
is the one that finds the package to carry the run's own commit and a complete inventory
(`ci-verify.py`, which runs `dispatch-host ci verify`), before it runs anything of the
package. Outside a PR, where `build` attests the package, `publish` then publishes it, once every suite but the browser one passed, as
`dispatch-main-<sha>` for 90 days: the Dev updater installs `main`'s, which carries Dev's app,
without waiting for the browser suite, the last to end, so Dev can serve a commit whose browser
tests then fail. A release takes its own run's only once that whole run passed. A release dispatches its own run on a temporary branch
at its commit, which builds or carries Production's app beside Dev's, and stamps its version into
that run's package ([Android apps](../../android/README.md#releases)). Once `main`'s push run of
the commit passed, the release names it (`tested-run`), and its run skips checks, core-lint,
core, core-integration, debug, api, collectors, collectors-host, scaffold-lint, scaffold and
browser, the suites that tested the source there, and keeps build and
smoke, which test its own package; the gate accepts them skipped only once GitHub answers that the
named run is `main`'s passed push run of the same commit.

A PR's newer push cancels its older run; each commit of `main` keeps its own. A failure that
isn't the change's own gets its failed jobs run again: `gh run rerun <id> --failed`.
`caches.yml` refills `main`'s caches on every push to it and each Monday, and `security.yml`
audits the dependencies nightly and runs CodeQL on each push to `main`; neither gates a merge.
A nightly audit that fails opens one issue labelled `main-advisory`, or comments on the one open,
and the next nightly that passes closes it (`advisory-issue.py`): look there before fixing one.

`dispatchdev` (`tooling/cli/`) holds what runs on a developer's machine, and `dispatchdev help`
lists it. `start` makes a change's worktree beside the clone, `pr` checks its PR's title and
body before opening it, and `finish` removes the change once it merged. `check`, `test` and
`verify` look at a branch before its PR; `api` (signed-in calls)
and `shot` (a PNG of a page, signed in once for each account) reach the dev server `npm run dev`
runs in the checkout, which records itself in `.runtime/dev-server.json` while it runs. They run
on Linux and macOS alike; `check`, `test` and `verify` first ask `tooling/ci/python.py` whether
`python3` can run them.
`dispatchdev build` builds the package's two executables, the backend and the support worker,
in one Cargo pass, through a cache keyed by their exact inputs and the compiler's fingerprint,
and packs the relay app's APKs CI signed, from the folder `DISPATCH_RELAY_APPS` names, in
`dashboard/relay/` ([Releases](../../android/README.md#releases)), which `npm run build` copies into
the package.
`dispatchdev test` runs the tests a change touches, committed or not, or `--all` of the Rust and
API tests, one at a time, a line each. Each run builds in a folder it holds under
`.test-build/`, without incremental data, and deletes it when it ends, with the release build
and package it made for the browser tests (`--keep` keeps them), so worktrees hold no test
builds and several can build at once. Their tests run one run at a time across every worktree:
another waits for the test slot, saying what holds it, and a run on a machine loaded past one
and a half times its cores says first that a test may fail for the load. The folders are numbered, so a run builds where the one
before it did, and sccache, which keys a compile by its paths, serves it that run's compiles.
Its commands, like `check`'s and `verify`'s, run in
systemd scopes of one slice, `app-dispatchdev.slice`, which shares a low CPU weight and a
memory ceiling between them, so Dev keeps priority. They are the first the out-of-memory killer
ends, before the agents' sessions, and stop when the session that started them ends.
`dispatchdev test --owner <owner>` runs one owner's tests of every kind the same way, as
`tooling/testing/owner-tests.ts` lists them, with the debug package for its browser tests;
`--only` keeps one kind and `--file` one file. `dispatchdev verify <feature>` looks at a feature
in progress, committed or not: `generate --check`, what a generator left to write, the rules,
TypeScript, the changed files' format and lint, then its own tests as `test --owner` runs them.
`dispatchdev check` stops a branch that isn't ready to push, on `main` or with changes not yet
committed, then runs the rule checks (`npm run check:rules`, everything a push can fail on
without a build), the TypeScript linter and clippy side by side, with the operator probes
compiled after clippy as CI's lint job compiles them; clippy builds in the checkout's own
`target`, so a run after a small change takes seconds. A clippy pass is kept, in the repository's shared Git
folder, for the Rust inputs it ran on, so clippy passes again without running until one of them
changes, and a whole pass is kept for the committed tree it ran on, so the same tree passes
again at once; `--plan` only names them.

Caches: only `main`'s reach every branch, since a PR's run saves caches only that PR reads.
`main`'s run of the build job saves the release executables it compiles, keyed by their Rust
inputs, which the build job outside a PR restores instead of compiling when the commit's Rust
is that of an earlier one (`main`'s run of the `debug` job saves the debug ones, a PR's its
own, for its later pushes whose Rust is the same). `caches.yml` refreshes the rest on every
push to `main`: Cargo's release dependencies, compiled there only when they changed and each
Monday, the CI
and host tools, the assessment fixture, the Playwright browser, the
BrowserOS package and the installed packages, which every job restores through
`.github/actions/setup-packages` instead of running `npm ci` (on a miss, `npm ci` installs from
npm's download cache, which `main` keeps for its lockfile). A run's own `tools` job builds
what its inputs lack for the jobs that start later in that run. GitHub keeps 10 GB of caches
and evicts the least recently used past that, so once `main`'s are saved, `caches.py prune`
deletes those newer ones of the same kind replaced and nothing read for a day, CodeQL's
whatever their last read, since only `main`'s analyses write them and nothing reads them, and
closed PRs' caches; `pr-caches.yml` deletes a PR's own as soon as it closes. A build job that
compiled keeps Cargo's `--timings` report of where the compile spent its time as an artifact. The
scaffold jobs compile a copy of the checkout, whose crates Cargo can't keep between runs, through
sccache (`.github/actions/setup-sccache`): `tooling/build/rustc-remap.py` compiles through it
whenever it is on PATH, and main's run saves its cache, one entry a job.

`tooling/cli/dispatchdev` runs a restored copy only on CI and only from the
workspace's own `.ci-tools` directory. Anywhere else it builds the binary once for each
version of its source, beside the repository's shared Git data, for every worktree to reuse.

The repository Cargo config runs `tooling/build/rustc-remap.py` for dependencies and workspace
crates, giving compiler paths neutral `/dispatch-build/...` prefixes. The wrapper's SHA-256
in `build.rustflags` invalidates Cargo's dependency objects when the policy changes; update
the hash after editing the wrapper. `check:rules` verifies it. Binary-cache schema 4 and the
tool/fixture keys fingerprint the wrapper and config. Only this exact config allows binary
reuse; custom configs, wrappers or overriding Rust flags (including empty and target-specific
environment flags) disable it. Packaging and the
artifact test run `tooling/security/check-build-paths.py` even for a reused executable, and
reject remaining local build paths without printing their contents. The first build after
adopting this policy recompiles dependencies. Compiler diagnostics use the neutral paths too.

Run the tests with:

```sh
cargo test --locked -p dispatchdev-cli -p dispatch-shared -p dispatch-host
python3 -m unittest discover -s tooling/tests -p '*_test.py'
python3 -m unittest discover -s ops/tests -p '*_test.py'
```

`check:rules` runs the source-only Python partition and every dashboard helper test without
compiling Rust. The dashboard tests are every owner's `tests/frontend/`, found where they
live, so a feature's own run without a list naming them. Each rule test, and each hook, has
60 s, and its file ends once its tests have, whatever it still holds open. A file with a test
that timeout cancelled, as a machine busy with other builds can, runs once more alone after the
other checks end, and only a failure, or a second timeout, fails it. The API job runs those
Python modules and the separate real compiler and
installed-manager modules once each. Native collector files run only in their collector
shards, so the API job does not launch them merely to skip their browser cases.
`tooling/tests/test-plan.test.ts` checks complete, disjoint file coverage against the commands
the runners actually use. Real compiler/manager modules are listed under `pythonIntegration`
in `test-plan.json`; the default unittest discovery command above still runs every module.
Live Rust operator probes require the explicit `operator-probes` feature; core CI typechecks
them without executing them.

`npm run check:privacy` scans publishable working files, also through `check:rules` before
pushes and the required `checks` job. It downloads the checksum-pinned Gitleaks release in
`tooling/security/gitleaks.json`, checks for private paths, emails and known identifiers,
and requires exact hashes for reviewed binary assets. Findings show locations and rules,
never matched values. The scan excludes private ignored state and external exports; review
prose and images manually. Git history gets the secret scan alone, nightly in
`security.yml`'s audit (`scan.py --history`), whose findings name the commit. Do not broaden
policy exceptions to silence a finding.
