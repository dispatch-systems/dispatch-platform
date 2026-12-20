import test from 'node:test';
import { holds } from './support/holds.js';
import { files, isTestFile, ownerOf, read } from './support/repo.js';
import { lexFile } from './support/rust.js';

// Who is acting in a DSP is the context's `acting`, and in a page the view's: whose name what
// they do there carries, and whose own what they keep there is. It is not always the account
// that is signed in, which only core reads: a feature that named the session's user would give
// what one person does to another's account.
const owned = (file: string) =>
  ['feature', 'collector'].includes(ownerOf(file)?.layer ?? '') && !isTestFile(file);

test("a feature's backend names who is acting, never the session's user", () => {
  holds(
    'acting',
    'backend',
    files
      .filter((file) => file.endsWith('.rs') && owned(file))
      .filter((file) => /\.\s*auth\s*\.\s*user\b/.test(lexFile(file).masked))
      .map((file) => `${file} reads auth.user: use the context's acting, or actor() for its id`),
  );
});

test("a feature's pages name who is acting, never the session's user", () => {
  holds(
    'acting',
    'frontend',
    files
      .filter((file) => /\.tsx?$/.test(file) && owned(file) && !file.includes('/generated/'))
      .filter((file) => /\bsession\??\s*\.\s*user\b/.test(read(file)))
      .map((file) => `${file} reads session.user: use the view's acting`),
  );
});
