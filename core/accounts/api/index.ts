import type { Narrow } from '../../foundation/api/narrow.js';
import type { Feature } from '../../tenancy/api/index.js';
import type { Role as GeneratedRole } from './generated/Role';
import type { DspView as GeneratedDspView } from './generated/DspView';
import type { PermissionId } from '../../tenancy/api/generated/custom-types.js';
export type { PublicUser as User } from './generated/PublicUser';
export type { Member as Membership } from './generated/Member';
export type { DspInvitation } from './generated/DspInvitation';
import { permissions } from '../../tenancy/api/generated/access-catalog.js';
export { permissions };
export type Permission = PermissionId;
/** `members` and `invitations` are counted by the role list only; a saved role has null. */
export type Role = Narrow<GeneratedRole, { permissions: Permission[] }>;
export type { DspSummary } from './generated/DspSummary';
export type { SessionResponse as SessionView } from './generated/SessionResponse';
export type { RuntimeSource } from './generated/RuntimeSource';
type ViewRole = Pick<Role, 'id' | 'name' | 'owner'>;
export type DspView = Narrow<
  GeneratedDspView,
  { permissions: Permission[]; features: Feature[]; role: ViewRole; roles?: ViewRole[] }
>;
export type { DspProfile } from './generated/DspProfile';
export type { SidebarArrangement } from './generated/SidebarArrangement';
export type { KeptPreference } from './generated/KeptPreference';
export type { PreferenceSaved } from './generated/PreferenceSaved';
export type { AccountLink } from './generated/AccountLink';
export type { AccountSession } from './generated/AccountSession';
export type { SecurityStatus } from './generated/SecurityStatus';
export type { PasskeySummary } from './generated/PasskeySummary';
export type { AuthenticatorSetup } from './generated/AuthenticatorSetup';
