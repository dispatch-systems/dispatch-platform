import test from 'node:test';
import {
  isAlias,
  isMap,
  isSeq,
  LineCounter,
  parseDocument,
  visit,
  type Document,
  type YAMLMap,
  type YAMLSeq,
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

/** A list's steps in the order they run, those of a `parallel` step among them. */
function* stepsOf(list: YAMLSeq, document: Document): Generator<YAMLMap> {
  for (const item of list.items) {
    const step = isAlias(item) ? item.resolve(document) : item;
    if (!isMap(step)) continue;
    const parallel = step.get('parallel', true);
    if (isSeq(parallel)) yield* stepsOf(parallel, document);
    else yield step;
  }
}

/** What GitHub would refuse of `file`'s background steps, each with where it is. */
function refused(file: string): string[] {
  const lines = new LineCounter();
  const document = parseDocument(read(file), { lineCounter: lines, merge: true });
  const problems = document.errors.map(
    (error) => `${file}:${error.linePos?.[0].line ?? 1} is not YAML: ${error.code}`,
  );
  visit(document, {
    Pair(_, pair) {
      if (!isSeq(pair.value) || String(pair.key) !== 'steps') return;
      const background = new Set<unknown>();
      for (const node of stepsOf(pair.value, document)) {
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
    },
  });
  return problems;
}

test('a step that waits for background steps is one GitHub accepts', () => {
  holds('workflows', 'background steps', [...workflows, ...actions].flatMap(refused));
});
