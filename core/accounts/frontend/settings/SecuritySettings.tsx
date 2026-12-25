import { PasswordPanel } from './PasswordPanel.js';
import { SessionsPanel } from './SessionsPanel.js';
import { MultiFactorPanel } from './MultiFactorPanel.js';
import './security.css';

export function SecuritySettings({ userId }: { userId: string }) {
  return (
    <div className="security-settings">
      <PasswordPanel />
      <MultiFactorPanel />
      <SessionsPanel userId={userId} />
    </div>
  );
}
