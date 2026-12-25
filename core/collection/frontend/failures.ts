import { title } from '../../shell/frontend/lib/format.js';
import { errorLabel } from '../../shell/frontend/runtime/api.js';

/**
 * What a collection or a sign-in ended with, by its code, naming the provider it was with. A
 * collector's own codes are worded in its manifest (`errors`).
 */
const failures: Record<string, (provider: string) => string> = {
  primary_credentials_rejected: (p) => `${p} refused the sign-in`,
  invalid_credentials: (p) => `${p} refused the sign-in`,
  security_answers_rejected: (p) => `${p} refused the security answers`,
  account_locked: (p) => `${p} locked the account`,
  manual_verification_required: (p) => `${p} needs verification — sign-in was challenged`,
  captcha_required: (p) => `${p} asked for a captcha — solve it there first`,
  invalid_verification_code: () => "That code didn't work",
  verification_expired: () => 'Verification expired before it was completed',
  provider_unavailable: (p) => `${p} is unavailable right now`,
  provider_timeout: (p) => `${p} took too long to respond`,
  provider_navigation_timeout: (p) => `${p} took too long to open`,
  provider_content_missing: (p) => `${p}'s page came without its data`,
  provider_content_timeout: (p) => `${p}'s page took too long to load`,
  connection_required: (p) => `${p} is not connected`,
  roster_not_complete: () => 'The roster was not complete yet',
  job_cancelled: () => 'The collection was cancelled',
  browser_unavailable: () => 'The collection browser was unavailable',
  browser_start_failed: () => 'The collection browser could not start',
  browser_lost: () => 'The collection browser stopped responding',
  browser_closed: () => 'The collection browser stopped responding',
  browser_command_timeout: () => 'The collection browser stopped responding',
  // An answer that wasn't the server's own, as `api` words it.
  request_failed: () => 'The request could not be completed.',
  invalid_api_response: () => 'The server returned an unexpected response. Refresh and try again.',
};

/**
 * Why a collection or a sign-in failed, as every page says it. A code nothing words reads as
 * the code itself, in plain words.
 */
export const failureText = (code: string, provider = 'The provider') =>
  failures[code]?.(provider) ?? errorLabel(code) ?? title(code);
