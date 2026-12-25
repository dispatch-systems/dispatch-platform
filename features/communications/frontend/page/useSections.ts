import { useRef } from 'react';
import type { Communications } from '../../api/index.js';
import { openingSection, SECTIONS, type Section } from '../inbox/sections.js';
import { useRemembered } from './useRemembered.js';

/**
 * The sections the DSP `dsp` has, as the list `read` says, and of them the one shown: the one
 * chosen, as `user` last did at `remembered`, else the one the page opened on, the first with
 * conversations as the DSP's list first reads, where it stays while it's open, though another
 * gains some; with none, Slack's, empty until it's connected. Until it's `caughtUp`, a list only
 * kept doesn't settle where it opened.
 */
export function useSections(dsp: string, remembered: string, user: string) {
  const [chosen, chooseSection] = useRemembered('section', remembered, user);
  const openedOn = useRef<{ dsp: string; section?: Section }>(undefined);
  const sectionsOf = (read: Communications | undefined, caughtUp: boolean) => {
    const sections: Section[] = SECTIONS.filter((each) => read && each.offered(read)).map(
      (each) => each.id,
    );
    let opened = openedOn.current;
    if (read && opened?.dsp !== dsp) {
      opened = { dsp, section: openingSection(sections, read) };
      if (caughtUp) openedOn.current = opened;
    }
    const section =
      sections.find((each) => each === chosen) ??
      sections.find((each) => each === opened?.section) ??
      sections[0] ??
      'slack';
    return { sections, section };
  };
  return { sectionsOf, chooseSection };
}
