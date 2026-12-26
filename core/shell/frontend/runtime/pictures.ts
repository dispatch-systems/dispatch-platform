import { dataCache } from './data-cache.js';
import { picture } from './transfer.js';

export type ShownPicture = { src: string; lost: () => void };
type Picture = {
  stop: AbortController;
  viewers: Set<(src?: string) => void>;
  src?: string;
};

// Only versioned People photos are shared. Changing session or DSP view clears them all.
const photos = new Map<string, Picture>();
dataCache.onClear(() => {
  for (const [url, photo] of photos) close(url, photo);
});

function close(url: string, photo: Picture) {
  if (photos.get(url) === photo) photos.delete(url);
  photo.stop.abort();
  if (photo.src) {
    URL.revokeObjectURL(photo.src);
    for (const show of photo.viewers) show();
  }
  photo.viewers.clear();
}

function open(url: string, shared: boolean): Picture {
  const photo: Picture = { stop: new AbortController(), viewers: new Set() };
  if (shared) photos.set(url, photo);
  const { signal } = photo.stop;
  void picture(url, signal)
    .then((blob) => {
      if (signal.aborted) return;
      photo.src = URL.createObjectURL(blob);
      for (const show of photo.viewers) show(photo.src);
    })
    .catch(() => close(url, photo));
  return photo;
}

/** Start once, near the screen. Leaving or losing the image releases only this box's share. */
export function watchPicture(
  box: Element,
  url: string,
  session: number | undefined,
  show: (image?: ShownPicture) => void,
) {
  let waiting = true;
  let photo: Picture | undefined;
  function display(src?: string) {
    show(src ? { src, lost } : undefined);
  }
  function lost() {
    if (!photo?.viewers.has(display)) return;
    leave();
    show();
  }
  const near = new IntersectionObserver(
    (entries) => {
      if (!waiting || !entries.some((entry) => entry.isIntersecting)) return;
      waiting = false;
      near.disconnect();
      if (session !== undefined && session !== dataCache.session) return;
      photo = session === undefined ? open(url, false) : (photos.get(url) ?? open(url, true));
      photo.viewers.add(display);
      if (photo.src) display(photo.src);
    },
    { rootMargin: '200px' },
  );
  near.observe(box);
  function leave() {
    waiting = false;
    near.disconnect();
    if (photo?.viewers.delete(display) && !photo.viewers.size) close(url, photo);
  }
  return leave;
}
