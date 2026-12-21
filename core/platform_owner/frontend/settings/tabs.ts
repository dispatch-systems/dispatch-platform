import { hashQuery } from '../../../shell/frontend/runtime/navigation.js';
import {
  linkSection,
  profileSection,
  securitySection,
  themeSection,
} from '../../../accounts/frontend/settings/sections.js';

/**
 * The platform owner's Settings tabs, in order: the account's own sections, each a tab at the
 * address a DSP's Settings gives its page, then their own account at a DSP.
 */
export const tabs = [
  { id: 'general', label: 'Profile', section: profileSection },
  { id: 'security', label: 'Security', section: securitySection },
  { id: 'theme', label: 'Theme', section: themeSection },
  { id: 'dsp-account', label: 'DSP account', section: linkSection },
] as const;
export const tabOf = (id: string) => tabs.find((tab) => tab.id === id);

/** The code of the tab the address names, so the page opens on it. */
export const preloadTab = () =>
  tabOf(hashQuery().get('tab') || tabs[0].id)?.section.load() ?? Promise.resolve();
