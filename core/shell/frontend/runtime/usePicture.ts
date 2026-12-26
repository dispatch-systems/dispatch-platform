import { useEffect, useMemo, useRef, useState } from 'react';
import { watchPicture, type ShownPicture } from './pictures.js';

/**
 * The picture at `url`, fetched once its box nears the screen, as an address the page shows:
 * an image's own address can't send the DSP's view. Only a person's versioned photo gives its
 * `session` to share that address. `lost` gives up on one the browser couldn't show.
 */
export function usePicture<T extends HTMLElement>(url: string | undefined, session?: number) {
  const box = useRef<T>(null);
  // Coming back to the same URL after leaving it needs a new address, too.
  const target = useMemo(() => ({ url, session }), [url, session]);
  const [shown, setShown] = useState<{ target: typeof target; image: ShownPicture }>();
  useEffect(() => {
    const at = box.current;
    if (!target.url || !at) return;
    return watchPicture(at, target.url, target.session, (image) =>
      setShown(image && { target, image }),
    );
  }, [target]);
  const image = shown?.target === target ? shown.image : undefined;
  return [box, image?.src, image?.lost] as const;
}
