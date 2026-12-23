import type { DspView, SessionView } from '../../../accounts/api/index.js';
import { ApiError } from './api.js';
import { openDsp } from './endpoints.js';
import { firstView } from './first-answers.js';
import { parseApiResponse } from './replies.js';

// The role a platform owner looks through survives a reload of this tab and is
// forgotten once they leave the DSP.
const VIEW_ROLE = 'dispatch-view-role';
let viewRole: string | null | undefined;
function savedRole(dspId: string) {
  if (viewRole === undefined)
    try {
      viewRole = sessionStorage.getItem(VIEW_ROLE);
    } catch {
      viewRole = null;
    }
  const [dsp, role] = viewRole?.split(' ') ?? [];
  return dsp === dspId ? role : undefined;
}
export function saveRole(dspId?: string, roleId?: string) {
  viewRole = dspId && roleId ? `${dspId} ${roleId}` : null;
  try {
    if (viewRole) sessionStorage.setItem(VIEW_ROLE, viewRole);
    else sessionStorage.removeItem(VIEW_ROLE);
  } catch {
    /* The role still applies until the page reloads. */
  }
}
const roleIn = (session: SessionView, dspId: string) =>
  session.user.platformOwner ? savedRole(dspId) : undefined;
/** The view the page came with, to show while `openView` opens it: none through a role. */
export async function heldView(session: SessionView, dspId: string): Promise<DspView | undefined> {
  const held = roleIn(session, dspId) ? undefined : firstView(dspId);
  if (held === undefined) return undefined;
  return (await parseApiResponse('/api/session/dsp', 'POST', held)) as DspView;
}
export async function openView(session: SessionView, dspId: string, current = () => true) {
  const roleId = roleIn(session, dspId);
  if (!roleId) return openDsp(dspId);
  try {
    return await openDsp(dspId, roleId);
  } catch (error) {
    // The DSP deleted the role being looked through; owner access remains.
    if (!(error instanceof ApiError) || error.code !== 'dsp_view_expired' || !current())
      throw error;
    saveRole();
    return openDsp(dspId);
  }
}
