import test from 'node:test';
import { holds } from './support/holds.js';
import { files, read } from './support/repo.js';

// GitHub refuses a whole workflow file for one step it can't accept, and then starts no check
// on the PR at all. No tool here reads the files as GitHub does, so this holds the rules it
// documents for steps that run in the background, the ones a linter doesn't know yet:
// https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax
const workflows = files.filter((file) => /^\.github\/workflows\/[^/]+\.ya?ml$/.test(file));
const actions = files.filter((file) => /^\.github\/actions\/[^/]+\/action\.ya?ml$/.test(file));

/** A step as its file writes it: where it starts, and its own keys with what follows each. */
interface Step {
  line: number;
  keys: Map<string, string>;
}

/** Each `steps:` list of `source`, a job's or an action's, as its steps in order. */
function stepLists(source: string): Step[][] {
  const lists: Step[][] = [];
  // The list being read: how far its `steps:` and its steps' dashes are indented.
  let open: { at: number; dash?: number; steps: Step[] } | undefined;
  for (const [index, text] of source.split('\n').entries()) {
    if (!text.trim() || text.trimStart().startsWith('#')) continue;
    const indent = text.length - text.trimStart().length;
    if (open && indent <= open.at) open = undefined;
    if (!open) {
      if (/^\s*steps:\s*(#.*)?$/.test(text)) lists.push((open = { at: indent, steps: [] }).steps);
      continue;
    }
    const item = /^\s*- (.*)$/.exec(text);
    open.dash ??= item ? indent : undefined;
    if (item && indent === open.dash) open.steps.push({ line: index + 1, keys: new Map() });
    // A step's own keys sit on its dash or two past it; anything deeper is a value's.
    const own = item && indent === open.dash ? item[1] : indent - 2 === open.dash ? text : '';
    const key = /^\s*([A-Za-z-]+):(.*)$/.exec(own ?? '');
    if (key) open.steps.at(-1)?.keys.set(key[1]!, key[2]!.replace(/\s+#.*$/, '').trim());
  }
  return lists;
}

/** The step ids a `wait` or `cancel` names: one, or a list in brackets. */
const named = (value: string) =>
  value
    .replace(/^\[|\]$/g, '')
    .split(',')
    .map((id) => id.trim().replace(/^['"]|['"]$/g, ''))
    .filter(Boolean);

test('a step that waits for background steps is one GitHub accepts', () => {
  holds(
    'workflows',
    'background steps',
    [...workflows, ...actions].flatMap((file) =>
      stepLists(read(file)).flatMap((steps) => {
        const background = new Set<string>();
        return steps.flatMap(({ line, keys }) => {
          const problems: string[] = [];
          const at = `${file}:${line}`;
          const waits = ['wait', 'wait-all', 'cancel'].find((key) => keys.has(key));
          if (waits && keys.has('if'))
            problems.push(`${at} a \`${waits}\` step always runs: it takes no \`if\``);
          for (const id of waits && waits !== 'wait-all' ? named(keys.get(waits)!) : [])
            if (!background.has(id))
              problems.push(`${at} \`${waits}\` names ${id}, no background step before it`);
          if (keys.get('background') === 'true') {
            if (actions.includes(file))
              problems.push(`${at} a composite action's steps can't run in the background`);
            const id = keys.get('id');
            if (id) background.add(id);
          }
          return problems;
        });
      }),
    ),
  );
});
