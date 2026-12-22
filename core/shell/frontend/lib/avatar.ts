// How a person without a photo is drawn on every page: their initials, in their tone.

/** A name's words, split on spaces. */
const words = (name: string) => name.split(/\s+/).filter(Boolean);

/**
 * Someone's initials: the first letter of each of their name's first two words, upper case,
 * so "Mary-Jane Smith" is MS; "?" for a name with none.
 */
export const initials = (name: string) =>
  words(name)
    .flatMap((word) => word.match(/[\p{L}\p{N}]/u) ?? [])
    .slice(0, 2)
    .join('')
    .toLocaleUpperCase('en-US') || '?';

/** The tone class someone's name selects, the same on every page (`.person-avatar.tone-*`). */
export const personTone = (name: string) => {
  const hash = [...words(name).join(' ').toLocaleUpperCase('en-US')].reduce(
    (sum, ch) => (sum * 31 + ch.codePointAt(0)!) >>> 0,
    0,
  );
  return `tone-${hash % 4}`;
};
