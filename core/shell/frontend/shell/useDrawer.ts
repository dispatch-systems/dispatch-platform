import { useCallback, useEffect, useRef, useState } from 'react';
import { useFocusTrap } from '../ui/useFocusTrap.js';

/**
 * The sidebar as a drawer over the page on a narrow screen: its element, for `drawer`, and
 * whether it is open (`mobile`), which holds the focus inside it.
 */
export function useDrawer() {
  const [mobile, setMobile] = useState(false);
  const drawer = useRef<HTMLElement>(null);
  const close = useCallback(() => setMobile(false), []);
  useEffect(() => {
    if (!mobile) return;
    // Navigation closes the drawer as it is asked for: a page or a DSP view that comes behind
    // one opened since does not.
    window.addEventListener('hashchange', close);
    // The drawer is there only while the menu button is (shell.css, up to 980px wide): widening
    // the window past it closes the drawer, so the page behind it isn't left inert.
    const narrow = matchMedia('(width <= 980px)');
    const widened = () => narrow.matches || close();
    narrow.addEventListener('change', widened);
    return () => {
      window.removeEventListener('hashchange', close);
      narrow.removeEventListener('change', widened);
    };
  }, [mobile, close]);
  useFocusTrap(drawer, { active: mobile, onEscape: close });
  return { drawer, mobile, setMobile, close };
}
