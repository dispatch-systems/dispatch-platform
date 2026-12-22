import test from 'node:test';
import {
  isAlias,
  isMap,
  isSeq,
  LineCounter,
  parseDocument,
  type Document,
  type YAMLMap,
} from 'yaml';
import { holds } from './support/holds.js';
import { files, read } from './support/repo.js';

// GitHub refuses a whole workflow file for one step it can't accept, and then starts no check
// on the PR at all. No tool here reads the files as GitHub does, so this holds the rules it
// documents for steps that run in the background, the ones a linter doesn't know yet:
// https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax
const workflows = files.filter((file) => /^\.github\/workflows\/[^/]+\.ya?ml$/.test(file));
const actions = files.filter((file) => /^\.github\/actions\/[^/]+\/action\.ya?ml$/.test(file));
/** The steps that hold a job until background steps end, or end one. */
const waits = ['wait', 'wait-all', 'cancel'];

/** `node`, or what it stands for when it is an alias. */
const resolved = (node: unknown, document: Document) =>
  isAlias(node) ? node.resolve(document) : node;

/** What `key` holds in the mapping `node`, through an alias on either. */
function held(node: unknown, key: string, document: Document): unknown {
  const map = resolved(node, document);
  return isMap(map) ? resolved(map.get(key, true), document) : undefined;
}

/** A list's steps in the order they run, those of a `parallel` step among them. */
function* stepsOf(list: unknown, document: Document): Generator<YAMLMap> {
  if (!isSeq(list)) return;
  for (const item of list.items) {
    const step = resolved(item, document);
    if (!isMap(step)) continue;
    const parallel = held(step, 'parallel', document);
    if (isSeq(parallel)) yield* stepsOf(parallel, document);
    else yield step;
  }
}

/** What GitHub would refuse of `file`'s background steps, each with where it is. */
function refused(file: string): string[] {
  const lines = new LineCounter();
  const document = parseDocument(read(file), { lineCounter: lines });
  const problems = document.errors.map(
    (error) => `${file}:${error.linePos?.[0].line ?? 1} is not YAML: ${error.code}`,
  );
  // The steps a file runs are each job's, or a composite action's: no other `steps` is one.
  const jobs = held(document.contents, 'jobs', document);
  const runs = [
    ...(isMap(jobs) ? jobs.items.map((job) => job.value) : []),
    held(document.contents, 'runs', document),
  ];
  for (const run of runs) {
    const background = new Set<unknown>();
    for (const node of stepsOf(held(run, 'steps', document), document)) {
      const at = `${file}:${lines.linePos(node.range![0]).line}`;
      const step = node.toJS(document) as Record<string, unknown>;
      const wait = waits.find((key) => key in step);
      if (wait && 'if' in step)
        problems.push(`${at} a \`${wait}\` step always runs: it takes no \`if\``);
      for (const id of wait && wait !== 'wait-all' ? [step[wait]].flat() : [])
        if (!background.has(id))
          problems.push(`${at} \`${wait}\` names ${String(id)}, no background step before it`);
      if (step.background !== true) continue;
      if (actions.includes(file))
        problems.push(`${at} a composite action's steps can't run in the background`);
      background.add(step.id);
    }
  }
  return problems;
}

test('a step that waits for background steps is one GitHub accepts', () => {
  holds('workflows', 'background steps', [...workflows, ...actions].flatMap(refused));
});
