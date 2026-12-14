import type { Plugin } from 'vite';
/** One of Emojibase's emoji, as much of it as the picker reads: `Entry` in Communications'
 * `emoji.ts`, which its test holds this to. */
type Entry = {
  emoji: string;
  label: string;
  group?: number;
  order?: number;
  version: number;
  tags?: string[];
  skins?: { emoji: string; tone?: number | number[]; version: number }[];
};

/** Emojibase's emoji with the fields the picker reads alone: under half of the 786 KB the
 * package ships. */
export const pickerEmoji = (entries: readonly Entry[]): Entry[] =>
  entries.map(({ emoji, label, group, order, version, tags, skins }) => ({
    emoji,
    label,
    group,
    order,
    version,
    tags,
    skins: skins?.map(({ emoji, tone, version }) => ({ emoji, tone, version })),
  }));

/** Emojibase's English data, bundled as the picker reads it. */
export function emojiData(): Plugin {
  return {
    name: 'dispatch-emoji-data',
    enforce: 'pre',
    transform(code, id) {
      const file = id.replaceAll('\\', '/').split('?')[0]!;
      if (!file.endsWith('/emojibase-data/en/data.json')) return undefined;
      return { code: JSON.stringify(pickerEmoji(JSON.parse(code) as Entry[])), map: null };
    },
  };
}
