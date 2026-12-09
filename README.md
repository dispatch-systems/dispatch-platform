# Dispatch

Dispatch combines a Rust backend, React dashboard, and an email delivery Worker.
Run commands from the repository root.

| Directory                   | Owns                                                                                                                                                                                                        |
| --------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `core/`                     | The platform, in parts; names no collector or feature                                                                                                                                                       |
| `collectors/`               | One directory per outside site: `paycom/`, `cortex/`                                                                                                                                                        |
| `features/`                 | One directory per feature: backend, API, frontend, migrations and tests                                                                                                                                     |
| `mcp/`                      | The MCP, whole: how outside agents connect, the tools they use and the Agents page                                                                                                                          |
| `app/`                      | The assembly: the `dispatch-backend` binary, the frontend entry, whole-product tests                                                                                                                        |
| `android/`                  | The Android apps, one Gradle build: DSP Dispatch: Relay                                                                                                                                                     |
| `services/cloudflare-mail/` | Email Worker and its generated environment types                                                                                                                                                            |
| `services/support-worker/`  | The AI Support worker and the Hermes profiles it runs                                                                                                                                                       |
| `tooling/`                  | `dispatchdev` (`cli/`), what it shares with the host manager (`shared/`), the rules a review is held to (`review/`), and build, CI, dev, scaffolding, testing, agent eval, asset, security and mail helpers |
| `ops/`                      | Host manager, launchers, systemd units and host scripts                                                                                                                                                     |

Dependencies point one way: `app → mcp → features → collectors → core`. Core, each collector,
each feature, the MCP and the app is its own crate, and each feature and collector declares what it
contributes in its manifest (`feature.rs`, `collector.rs`). Only `app/` lists them: its list of
features, and their place in its Cargo manifest, are written from the folders in `features/`, so
adding a feature is adding its folder, and its `place` in its manifest sets where it is listed.
Rust owns punch interpretation and meal assessment; the dashboard formats typed assessment
results. Each owner's frontend fills the shell's slots from `frontend/feature.ts`, which loads
its `index.ts` lazily, and the platform owner's pages from `frontend/platform-slots.ts`; only
`app/frontend/features.ts` lists them. Styles live with their owner;
`core/shell/frontend/styles.css` sets the global import order. An owner's API types
(`api/index.ts`, `api/generated/`) and tooling never import frontend code; its `api/client.ts`,
the calls its pages make, runs on the shell's runtime.

## An owner's folder

A feature, a collector and a part of core are made of the same few folders, one kind of piece
in each. `app/tests/rules/anatomy.test.ts` refuses anything else at an owner's root, and
`dispatchdev new` writes them.

| Folder          | Holds                                                                                                                |
| --------------- | -------------------------------------------------------------------------------------------------------------------- |
| `backend/`      | Its logic and storage, in Rust                                                                                       |
| `api/`          | Its routes, their types, the TypeScript written from them (`generated/`), and the calls its pages make (`client.ts`) |
| `frontend/`     | Its screens and styles; `feature.ts` fills the shell's slots                                                         |
| `migrations/`   | Its SQL, a folder for each database                                                                                  |
| `tests/<kind>/` | Its tests: `backend`, `api`, `browser`, `frontend`, `native`, and `support` for what they share                      |
| `tooling/`      | Scripts that make what it ships, such as artwork                                                                     |
| `integrations/` | A feature's integrations through a connection, a folder each                                                         |
| `contract/`     | What a feature exposes to other features and to agent tools, a crate of its own                                      |

A feature's root holds these beside its `Cargo.toml`, its manifest `feature.rs` and its
`README.md`. A part of core has no crate or manifest of its own: core is one crate, its parts
folders beside `core/Cargo.toml` and `core/core.rs`. A collector's root holds `collector.rs` and,
in place of `backend/`, a folder for each thing it does: `connection/` (signing in and staying
signed in), `discovery/` (what a collection covers), `collections/` (one folder each),
`scripts/` (what runs in the site's pages), `fixtures/` (what fixture mode answers instead of the
site) and `probes/` (operator-only measurements); its `api/` holds `generated/` alone. The MCP
is one owner in `mcp/`, with a feature's pieces and its tools in `tools/`. What each manifest
declares is in [core/manifest/README.md](core/manifest/README.md), and what `app/` adds in
[app/README.md](app/README.md).

## Development

`./setup` makes a clone ready on Linux or macOS: the Node `.node-version` pins, the Rust
`rust-toolchain.toml` names, the packages, the first build, and the private agent docs, linked
into the folder that holds the clone, where Claude and Codex sessions start. It needs git,
Python 3.11 or later as `python3`, and a C compiler, and runs again at any time. It puts `dispatchdev` on PATH, which runs the current checkout's own
`tooling/cli/dispatchdev`, built on its first run.

```sh
git clone https://github.com/dispatch-systems/dispatch-platform.git repo
cd repo && ./setup
dispatchdev start <name>   # a worktree for the change in ../worktrees/<name>, off origin/main
npm run dev                # in it: the dashboard on demo data, at the link it prints
dispatchdev check          # once it's committed: the rule checks, the linter and clippy
dispatchdev preview        # a change to what a page shows: screenshots and a link, before its PR
dispatchdev pr --skeleton --title "<title>"   # starts the PR's body; write it, then:
dispatchdev pr             # checks the title, body and check's pass, pushes, opens or updates the PR
dispatchdev review prepare --pass 1   # its tier, and the pass's brief unless it needs no review
dispatchdev merge          # once its checks pass and its review is done
dispatchdev landed         # waits for main's own run of the merge, which is yours until it passes
dispatchdev finish <name>  # once that passed: the worktree, its branches and scratch folder go
dispatchdev owed           # each change in progress: where it stands, what's next, whose move
```

The PR's checks run every suite on GitHub, and it's squash-merged by hand once they pass; Dev
installs each merge. Its title and body become the squash commit, and the release notes take
its Summary. While `npm run dev` runs, `dispatchdev shot --page <page>` saves a PNG of a page
and `dispatchdev api GET /api/session` makes a signed-in call; a backend change needs
`npm run dev` started again.

Every owner keeps its tests in `tests/<kind>/`. `dispatchdev test` runs the ones a change
touches, `--owner <owner>` one owner's of every kind; `npm test` discovers the TypeScript tests,
and the Python tests run with `python3 -m unittest discover -s tooling/tests -p '*_test.py'` and
`-s ops/tests`. `dispatchdev new feature <name>` and `dispatchdev new collector <site>` start a
feature or a collector that already builds and passes its checks, and `dispatchdev new tool
<name>` a tool agents can use, in `mcp/tools/`. `dispatchdev list` and `dispatchdev explain
<owner>` say what the product has and what an owner is made of.

`dispatchdev generate` lists the features in `app/`, then writes each owner's API types from
Rust into its `api/generated/`, which the owner's `api/` narrows and checks, and the snapshots
the app's tests hold. Normal Rust tests verify them without rewriting
files. Generated types, schema snapshots and approved artwork remain with their owners.

Installed hosts run their installed copies of `ops/launchers/` and the built artifact, never
repository paths. Building the backend and checking a branch before its PR run through
`dispatchdev` (`tooling/cli/`), and artifact verification, releases, fresh setup and the
updaters through the Rust host manager (`ops/host-manager/`); what both use is in
`tooling/shared/`. See [tooling/ci/README.md](tooling/ci/README.md) for the pipeline and
[ops/releasing.md](ops/releasing.md) for Dev-only backup and upgrade verification;
[ops/rollback-storage.md](ops/rollback-storage.md) lists the storage kept only so a release can
be rolled back.

## License

Copyright 2026 Dillon Lillehaug. Dispatch is source-available under the Functional Source
License, version 1.1, with Apache 2.0 as its future license ([LICENSE](LICENSE)). Anyone may use,
change and share it, including running it for their own business, but not offer it or anything
built from it to others as a competing commercial product or service, hosted or not. Two years
after each version is released, that version is also available under the Apache License 2.0. The
dashboard's account menu links each running build to its source.
