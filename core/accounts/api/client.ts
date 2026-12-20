import { useData } from '../../shell/frontend/runtime/data-reads.js';
import type {
  AccountLink,
  AccountSession,
  DspSummary,
  PasskeySummary,
  SecurityStatus,
} from './index.js';

// The account's endpoints, as its Settings panels call them.

export const useSecurityStatus = () => useData<SecurityStatus>('/api/auth/security/status');
export const usePasskeys = () => useData<PasskeySummary[]>('/api/auth/security/passkeys');
export const useAccountSessions = () => useData<AccountSession[]>('/api/auth/security/sessions');
export const useAccountLink = () => useData<AccountLink | null>('/api/auth/security/link');
/** Every DSP, as a platform owner chooses among them. */
export const useDsps = () => useData<DspSummary[]>('/api/platform/dsps');
