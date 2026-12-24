import { useEffect, useRef, useState } from 'react';
import { useFocusTrap } from '../ui/useFocusTrap.js';

/**
 * The sidebar as a drawer over the page on a narrow screen: its element, for `drawer`, and
 * whether it is open (`mobile`), which holds the focus inside it.
 */
export function useDrawer(page: string, dspId?: string) {
  const [mobile, setMobile] = useState(false);
  const drawer = useRef<HTMLElement>(null);
  // Navigation closes the drawer; a DSP view that finishes loading behind it does not.
  useEffect(() => setMobile(false), [page, dspId]);
  // The drawer is there only while the menu button is (shell.css, up to 980px wide): widening
  // the window past it closes the drawer, so the page behind it isn't left inert.
  useEffect(() => {
    if (!mobile) return;
    const narrow = matchMedia('(width <= 980px)');
    const widened = () => narrow.matches || setMobile(false);
    narrow.addEventListener('change', widened);
    return () => narrow.removeEventListener('change', widened);
  }, [mobile]);
  const close = () => setMobile(false);
  useFocusTrap(drawer, { active: mobile, onEscape: close });
  return { drawer, mobile, setMobile, close };
}
