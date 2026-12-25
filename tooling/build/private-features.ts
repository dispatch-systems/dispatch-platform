import fs from 'node:fs';
import path from 'node:path';
import type { Plugin, Rolldown } from 'vite';
import { featureAt, featureLocations } from '../shared/features.js';

type Audience = {
  owner?: string;
  platform?: boolean;
  feature?: string;
  styles?: string[];
  imports?: string[];
};
const ENTRY = '/custom/';
const VIRTUAL = '\0dispatch-custom:';
const PLATFORM = '\0dispatch-custom-platform';
const normalized = (file: string) => file.replaceAll('\\', '/').split('?')[0]!;

/** Custom entries are independent build inputs, never an import map in the public app. */
export function privateFeatures(directory: string): Plugin {
  const root = fs.realpathSync(directory);
  const features = featureLocations(root).filter((feature) => feature.owner);
  const byName = new Map(features.map((feature) => [feature.name, feature]));
  const featureOf = (id: string) => {
    if (id.startsWith(VIRTUAL)) return byName.get(id.slice(VIRTUAL.length));
    const file = normalized(id);
    // Vite's emitted assets name their sources relative to its app/frontend root.
    const absolute = path.isAbsolute(file) ? file : path.resolve(root, 'app/frontend', file);
    const relative = path.posix.relative(normalized(root), normalized(absolute));
    return featureAt(relative)?.owner ? featureAt(relative) : undefined;
  };
  const platform = (id: string) =>
    id === PLATFORM ||
    /\/core\/(?:platform_owner\/api\/(?:runtime\.ts|generated\/custom-labels\.ts)|tenancy\/api\/generated\/audit-subjects\.ts)$/.test(
      normalized(id),
    );
  const audienceOf = (ids: readonly string[]): Audience | undefined => {
    const owners = new Set(ids.flatMap((id) => featureOf(id)?.owner ?? []));
    const ownerOnly = ids.some(platform);
    if (owners.size > 1 || (owners.size && ownerOnly))
      throw new Error('A private chunk mixes DSP owners or platform-only code');
    const owner = [...owners][0];
    return owner ? { owner } : ownerOnly ? { platform: true } : undefined;
  };
  return {
    name: 'dispatch-private-features',
    config() {
      return {
        build: {
          rolldownOptions: {
            // These entries are imported by server-supplied URLs, so the public graph does
            // not reference their exports. Keep the manifests and catalogs they expose.
            preserveEntrySignatures: 'exports-only',
            ...(features.length
              ? {
                  input: {
                    index: path.join(root, 'app/frontend/index.html'),
                    'owner-platform': `${ENTRY}platform.js`,
                    ...Object.fromEntries(
                      features.map((feature) => [
                        `custom-${feature.name.replaceAll('_', '-')}`,
                        `${ENTRY}${feature.name}.js`,
                      ]),
                    ),
                  },
                }
              : {}),
            output: {
              codeSplitting: {
                groups: [
                  {
                    name(id) {
                      const feature = featureOf(id);
                      return feature
                        ? `custom-${feature.name.replaceAll('_', '-')}`
                        : platform(id)
                          ? 'owner-runtime'
                          : null;
                    },
                    priority: 50,
                    entriesAware: true,
                  },
                ],
              },
              chunkFileNames(chunk) {
                const audience = audienceOf([...chunk.moduleIds, chunk.facadeModuleId ?? '']);
                if (audience?.owner) return `assets/custom-${audience.owner}-[name]-[hash].js`;
                if (audience?.platform) return 'assets/owner-[name]-[hash].js';
                const owner = /[\\/]([^\\/]+)[\\/]frontend[\\/]index\.tsx?$/.exec(
                  chunk.facadeModuleId ?? '',
                )?.[1];
                // Rolldown can name shared public dependencies after their private entry
                // importers. Those importer names must not escape through public URLs.
                if (chunk.name.includes('custom-')) return 'assets/shared-[hash].js';
                return `assets/${chunk.name === 'frontend' && owner ? owner : '[name]'}-[hash].js`;
              },
              assetFileNames(asset) {
                const audience = audienceOf(asset.originalFileNames);
                if (audience?.owner)
                  return `assets/custom-${audience.owner}-[name]-[hash][extname]`;
                // A public stylesheet a custom feature imports too can be named after it, as a
                // chunk can.
                if (asset.names.some((name) => name.includes('custom-')))
                  return 'assets/shared-[hash][extname]';
                return 'assets/[name]-[hash][extname]';
              },
            },
          },
        },
      };
    },
    resolveId(id) {
      if (features.length && id === `${ENTRY}platform.js`) return PLATFORM;
      if (id.startsWith(ENTRY) && id.endsWith('.js') && byName.has(id.slice(ENTRY.length, -3)))
        return VIRTUAL + id.slice(ENTRY.length, -3);
      return null;
    },
    load(id) {
      if (id === PLATFORM) {
        const frontends = features.filter((feature) =>
          fs.existsSync(path.join(root, feature.dir, 'frontend/feature.ts')),
        );
        return (
          frontends
            .map(
              (feature, index) =>
                `import { feature as feature${index} } from ${JSON.stringify(path.join(root, feature.dir, 'frontend/feature.ts'))};`,
            )
            .join('\n') +
          `\nexport const features = [${frontends.map((_, index) => `feature${index}`).join(',')}];\n` +
          `export { featureLabels, permissionLabels } from ${JSON.stringify(path.join(root, 'core/platform_owner/api/generated/custom-labels.ts'))};\n`
        );
      }
      if (!id.startsWith(VIRTUAL)) return null;
      const feature = byName.get(id.slice(VIRTUAL.length))!;
      const from = path.join(root, feature.dir, 'frontend/feature.ts');
      const catalog = path.join(root, feature.dir, 'api/generated/private-catalog.ts');
      const manifest = fs.existsSync(from)
        ? `export { feature } from ${JSON.stringify(from)};\n`
        : `export const feature = { name: ${JSON.stringify(feature.name)} };\n`;
      return (
        manifest +
        (fs.existsSync(catalog)
          ? `export * from ${JSON.stringify(catalog)};\n`
          : 'export const peopleKinds = []; export const peopleSources = []; export const peopleFeatures = [];\n')
      );
    },
    generateBundle(_, bundle) {
      const privateAssets: Record<string, Audience> = {};
      const mark = (file: string, audience: Audience) => {
        const previous = privateAssets[`/${file}`];
        if (
          previous &&
          (previous.owner !== audience.owner || previous.platform !== audience.platform)
        )
          throw new Error(`Private asset ${file} belongs to more than one audience`);
        privateAssets[`/${file}`] = { ...previous, ...audience };
      };
      for (const file of Object.values(bundle)) {
        const audience =
          file.type === 'chunk'
            ? audienceOf([...file.moduleIds, file.facadeModuleId ?? ''])
            : audienceOf(file.originalFileNames);
        if (!audience) continue;
        if (file.type === 'chunk') {
          const entry = file.facadeModuleId?.startsWith(VIRTUAL)
            ? file.facadeModuleId.slice(VIRTUAL.length)
            : file.facadeModuleId === PLATFORM
              ? 'platform'
              : undefined;
          mark(file.fileName, { ...audience, ...(entry ? { feature: entry } : {}) });
          for (const css of file.viteMetadata?.importedCss ?? []) mark(css, audience);
        } else mark(file.fileName, audience);
      }
      // A public entry may never pull private code or styles into another DSP's browser.
      for (const file of Object.values(bundle)) {
        if (file.type !== 'chunk') continue;
        const from = privateAssets[`/${file.fileName}`];
        for (const dependency of [
          ...file.imports,
          ...file.dynamicImports,
          ...(file.viteMetadata?.importedCss ?? []),
          ...(file.viteMetadata?.importedAssets ?? []),
        ]) {
          const to = privateAssets[`/${dependency}`];
          if (to?.platform && !from && file.dynamicImports.includes(dependency)) continue;
          if (
            to &&
            (!from ||
              (to.platform && !from.platform) ||
              (to.owner && !from.platform && from.owner !== to.owner))
          )
            throw new Error(
              `${file.fileName} imports an asset outside its audience: ${dependency}`,
            );
        }
      }
      const reached = (from: string, next: (chunk: Rolldown.OutputChunk) => string[]) => {
        const chunks = new Map<string, Rolldown.OutputChunk>();
        const visit = (name: string) => {
          const chunk = bundle[name];
          if (chunks.has(name) || chunk?.type !== 'chunk') return;
          chunks.set(name, chunk);
          next(chunk).forEach(visit);
        };
        visit(from);
        return chunks;
      };
      // What a file can't run without, itself among it. A page's own code loads as it's opened.
      const needs = (file: string) => [...reached(file, (chunk) => chunk.imports).keys()];
      const sourceNeeds = (source: string) => {
        const from = normalized(path.join(root, source));
        const chunk = Object.values(bundle).find(
          (file) => file.type === 'chunk' && normalized(file.facadeModuleId ?? '') === from,
        );
        return chunk ? needs(chunk.fileName) : [];
      };
      const page = new Set(sourceNeeds('app/frontend/index.html'));
      const loader = sourceNeeds('app/frontend/custom-features.ts');
      for (const [file, entry] of Object.entries(privateAssets)) {
        if (!entry.feature) continue;
        const name = file.slice(1);
        const styles = new Set<string>();
        const chunks = reached(name, (chunk) => [...chunk.imports, ...chunk.dynamicImports]);
        for (const chunk of chunks.values())
          for (const css of chunk.viteMetadata?.importedCss ?? []) styles.add(`/${css}`);
        entry.styles = [...styles].filter((style) => privateAssets[style]?.owner === entry.owner);
        // The page the server answers names a DSP's own entries, and with them what loading one
        // asks for next: what it imports and the code that loads it, past the page's own files.
        if (entry.owner)
          entry.imports = [...new Set([...needs(name), ...loader])]
            .filter((needed) => needed !== name && !page.has(needed))
            .map((needed) => `/${needed}`);
      }
      this.emitFile({
        type: 'asset',
        fileName: 'private-assets.json',
        source: JSON.stringify(privateAssets) + '\n',
      });
    },
  };
}
