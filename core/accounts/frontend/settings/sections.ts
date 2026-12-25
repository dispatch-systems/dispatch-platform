import { createElement, lazy } from 'react';
import type { CustomSection } from '../../../shell/frontend/runtime/slots.js';

// The account's own Settings sections, each its member's own: core declares them on a DSP's
// Settings, on its Profile, Security and Theme pages, and the platform owner's Settings shows
// them alone, a tab each, with the one only a platform owner has: their own account at a DSP.

const loadProfile = () => import('./ProfileBadge.js');
const loadSecurity = () => import('./SecuritySettings.js');
const loadTheme = () => import('./ThemeSection.js');
const loadLink = () => import('./AccountLinkPanel.js');
const ProfileBadge = lazy(() => loadProfile().then((m) => ({ default: m.ProfileBadge })));
const SecuritySettings = lazy(() => loadSecurity().then((m) => ({ default: m.SecuritySettings })));
const ThemeSection = lazy(() => loadTheme().then((m) => ({ default: m.ThemeSection })));
const AccountLinkPanel = lazy(() => loadLink().then((m) => ({ default: m.AccountLinkPanel })));

export const profileSection: CustomSection = {
  id: 'accounts.profile',
  load: loadProfile,
  render: ({ session, view }) => createElement(ProfileBadge, { session, view }),
};
export const securitySection: CustomSection = {
  id: 'accounts.security',
  load: loadSecurity,
  render: ({ session }) => createElement(SecuritySettings, { userId: session.user.id }),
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
