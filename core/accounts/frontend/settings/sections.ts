import { createElement } from 'react';
import { component, loads } from '../../../shell/frontend/runtime/code.js';
import type { CustomSection } from '../../../shell/frontend/runtime/slots.js';

// The account's own Settings sections, each its member's own: core declares them on a DSP's
// Settings, on its Profile, Security and Theme pages, and the platform owner's Settings shows
// them alone, a tab each, with the one only a platform owner has: their own account at a DSP.

const loadProfile = loads(() => import('./ProfileBadge.js'));
const loadSecurity = loads(() => import('./SecuritySettings.js'));
const loadTheme = loads(() => import('./ThemeSection.js'));
const loadLink = loads(() => import('./AccountLinkPanel.js'));
const ProfileBadge = component(loadProfile, (m) => m.ProfileBadge);
const SecuritySettings = component(loadSecurity, (m) => m.SecuritySettings);
const ThemeSection = component(loadTheme, (m) => m.ThemeSection);
const AccountLinkPanel = component(loadLink, (m) => m.AccountLinkPanel);

export const profileSection: CustomSection = {
  id: 'accounts.profile',
  load: loadProfile,
  render: ({ session, view }) => createElement(ProfileBadge, { session, view }),
};
export const securitySection: CustomSection = {
  id: 'accounts.security',
  load: loadSecurity,
  render: () => createElement(SecuritySettings),
};
export const themeSection: CustomSection = {
  id: 'accounts.theme',
  load: loadTheme,
  render: ({ session }) => createElement(ThemeSection, { userId: session.user.id }),
};
export const linkSection: CustomSection = {
  id: 'accounts.link',
  load: loadLink,
  render: () => createElement(AccountLinkPanel),
};
