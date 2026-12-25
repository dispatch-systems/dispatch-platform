# App

The assembly: the one place that lists every owner, builds the product from them, and tests
what only the whole product shows. It owns no behavior of its own. Dependencies end here:
`app → mcp → features → collectors → core`.

| Folder       | Holds                                                                                                                                                                                                                                                                                                   |
| ------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `backend/`   | The `dispatch-backend` crate and binary. `features.rs` lists every feature for the registry, `main.rs` runs its commands (`cli.rs`: `serve`, `bootstrap`, `seed`, `backups` and the rest) or, as `dispatch-backend host`, the host manager, and `routes.rs` says what a path no route matches asks for. |
| `frontend/`  | The dashboard's entry: `main.tsx`, the page and its routes (`routes.tsx`), who is let in (`useAppAdmission.ts`), every owner's frontend manifest (`features.ts`), and the loading of custom features, which only their DSPs are sent (`private-features.ts`, `custom-features.ts`).                     |
| `generated/` | What `dispatchdev generate` writes of the whole product: what each feature declares (`features.json`), and the first part of every path the backend answers (`backend-paths.json`), which the dev server sends on to it.                                                                                |
| `tests/`     | The tests that need several owners, by kind as an owner's are, and `rules/`.                                                                                                                                                                                                                            |

`backend/features.rs`, the crate's feature list in `backend/Cargo.toml` and
`frontend/features.ts` are written from the folders in `features/` by `dispatchdev generate`:
adding a feature is adding its folder, never editing these.

## Tests

- `tests/backend/` and its `integration/` program run the whole registry: the catalog, the
  schema of every database and their snapshots in `snapshots/`, every route's access
  (`integration/http_routes.rs`, held to each owner's `tests/api/routes.txt`), the agent tools'
  snapshot, and what features do together.
- `tests/api/`, `tests/browser/` and `tests/native/` are an owner's kinds, for behavior that
  crosses owners.
- `tests/rules/` reads the source on purpose, to hold how the code is put together: an owner's
  folders (`anatomy`), who may import whom (`dependencies`, `encapsulation`, `ownership`), the
  manifest's slots and their documentation (`slots`, `catalogue`), names, migrations, error
  wording, and the tests' own rules (`tests`). A rule that fails names the file and what to
  change.
