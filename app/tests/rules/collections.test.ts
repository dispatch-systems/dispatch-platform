import test from 'node:test';
import { localDependencies, readCrate } from './support/cargo.js';
import { collections, keepers, kept } from './support/manifests.js';
import { holds } from './support/holds.js';
import { features, type Owner } from './support/repo.js';
import { rust } from './support/rust.js';

// Collectors gather, features keep: each collection's data goes to the one feature that keeps
// it.

/** The collectors a feature uses: its Cargo.toml's. */
const uses = (owner: Owner) =>
  new Set(
    localDependencies(readCrate(`${owner.dir}/Cargo.toml`), rust().crates).filter((dir) =>
      dir.startsWith('collectors/'),
    ),
  );

test('every collection has exactly one keeper, and every keeper keeps a collection', () => {
  const offered = collections();
  const keeping = features().flatMap((owner) =>
    kept(owner).map((keeper) => ({ owner, ...keeper })),
  );
  const wrong: string[] = [];
  for (const collection of offered) {
    const by = keeping.filter((keeper) => keeper.jobKind === collection.jobKind);
    if (by.length !== 1)
      wrong.push(`${collection.owner.dir}'s ${collection.jobKind} has ${by.length} keepers`);
  }
  for (const keeper of keeping)
    if (!offered.some((collection) => collection.jobKind === keeper.jobKind))
      wrong.push(
        `${keeper.at} keeps ${keeper.jobKind ?? 'nothing it names'}, which no collector collects`,
      );
  // A keeper no manifest lists keeps nothing, and only a feature keeps.
  for (const keeper of keepers())
    if (
      keeper.owner.layer !== 'feature' ||
      !kept(keeper.owner).some(({ at }) => at === `${keeper.owner.dir}: ${keeper.type}`)
    )
      wrong.push(`${keeper.file}: ${keeper.type} is a keeper no feature's manifest lists`);
  if (!offered.length) wrong.push('no collector declares a collection');
  holds('collections', 'keepers', wrong);
});

test('a feature keeps only collections of the collectors it uses', () => {
  const wrong: string[] = [];
  for (const owner of features())
    for (const keeper of kept(owner)) {
      const collection = collections().find((c) => c.jobKind === keeper.jobKind);
      if (collection && !uses(owner).has(collection.owner.dir))
        wrong.push(
          `${keeper.at} keeps ${collection.jobKind} from ${collection.owner.dir}, which it does not use`,
        );
    }
  holds('collections', 'collectors used', wrong);
});
