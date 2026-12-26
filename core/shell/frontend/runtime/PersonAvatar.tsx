import { initials, personTone } from '../lib/avatar.js';
import { dataCache } from './data-cache.js';
import { usePicture } from './usePicture.js';

/** The address of the photo of the person `code` names, at its `version`, which it carries. */
const personPhoto = (code: string, version: string) =>
  `/api/dsp/people/${encodeURIComponent(code)}/photo?v=${version.slice(0, 16)}`;

/**
 * A person: the photo of the person `code` names, at the version `photo` names, once it nears
 * the screen, and their initials in their tone until it comes or without one. Its owner's
 * `className` sizes it.
 */
export function PersonAvatar({
  name,
  code,
  photo,
  className,
}: {
  name: string;
  code?: string | null;
  photo?: string | null;
  className?: string;
}) {
  const [box, src, lost] = usePicture<HTMLSpanElement>(
    code && photo ? personPhoto(code, photo) : undefined,
    dataCache.session,
  );
  return (
    <span
      ref={box}
      className={`person-avatar ${personTone(name)}${className ? ` ${className}` : ''}`}
      aria-hidden="true"
    >
      {src ? <img src={src} alt="" onError={lost} /> : initials(name)}
    </span>
  );
}
