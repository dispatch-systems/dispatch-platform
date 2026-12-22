import fs from 'node:fs';
import path from 'node:path';
import type { Plugin } from 'vite';
import { featureLocations } from '../shared/features.js';

const VIRTUAL = '\0dispatch-frame:';

/** A feature's frame: the page of its own that `frontend/frames/<name>/frame.tsx` draws. */
type Frame = { id: string; file: string };

/** Every feature's frames, each named `frame-<feature>-<name>` with `-` for `_`. */
function framesOf(root: string): Frame[] {
  return featureLocations(root).flatMap((feature) => {
    const dir = path.join(root, feature.dir, 'frontend/frames');
    if (!fs.existsSync(dir)) return [];
    // A custom feature's files are its DSP's alone, and a frame's script is served to anyone.
    if (feature.owner) throw new Error(`${feature.dir}: a custom feature has no frames yet`);
    return fs
      .readdirSync(dir, { withFileTypes: true })
      .filter((entry) => entry.isDirectory())
      .map((entry) => {
        const file = ['frame.tsx', 'frame.ts']
          .map((name) => path.join(dir, entry.name, name))
          .find((candidate) => fs.existsSync(candidate));
        if (!file) throw new Error(`${feature.dir}/frontend/frames/${entry.name} has no frame.tsx`);
        return { id: `frame-${feature.name}-${entry.name}`.replaceAll('_', '-'), file };
      });
  });
}

/**
 * Builds each feature's frames as pages of their own. The server's page for a frame
 * (`core/server/backend/http/frame.rs`) names its script at one address that never changes,
 * `/assets/<id>.js`, on the dev server as in a build: a small loader that brings in the
 * frame's code and styles, which keep their hashed names.
 */
export function frames(directory: string): Plugin {
  const root = fs.realpathSync(directory);
  const all = framesOf(root);
  const byId = new Map(all.map((frame) => [frame.id, frame]));
  const idOf = (url: string) => /^\/assets\/(frame-[a-z0-9-]+)\.js$/.exec(url)?.[1];
  let serving = false;
  return {
    name: 'dispatch-frames',
    config(_, { command }) {
      serving = command === 'serve';
      if (!all.length) return {};
      return {
        build: {
          rolldownOptions: {
            input: {
              index: path.join(root, 'app/frontend/index.html'),
              ...Object.fromEntries(all.map((frame) => [frame.id, `/assets/${frame.id}.js`])),
            },
            output: {
              entryFileNames: (chunk) =>
                byId.has(chunk.name) ? 'assets/[name].js' : 'assets/[name]-[hash].js',
            },
          },
        },
      };
    },
    resolveId(id) {
      const frame = idOf(id);
      return frame && byId.has(frame) ? VIRTUAL + frame : null;
    },
    load(id) {
      if (!id.startsWith(VIRTUAL)) return null;
      const entry = `import(${JSON.stringify(byId.get(id.slice(VIRTUAL.length))!.file)});\n`;
      // The dev server's React components expect what its own page sets up before them.
      return serving
        ? `import { injectIntoGlobalHook } from '/@react-refresh';\n` +
            `injectIntoGlobalHook(window);\n` +
            `window.$RefreshReg$ = () => {};\n` +
            `window.$RefreshSig$ = () => (type) => type;\n` +
            entry
        : entry;
    },
  };
}
