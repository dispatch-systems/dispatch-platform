import { useState } from 'react';
import { useAccountLink } from '../../api/client.js';
import { api } from '../../../shell/frontend/runtime/api.js';
import { PersonAvatar } from '../../../shell/frontend/runtime/PersonAvatar.js';
import { useAction } from '../../../shell/frontend/runtime/useAction.js';
import { DataState, ErrorBox } from '../../../shell/frontend/ui/index.js';
import { LinkAccountDialog } from './LinkAccountDialog.js';
import './security.css';

/** The platform owner's own account at one DSP: the one they are linked to, or the way to link. */
export function AccountLinkPanel() {
  const link = useAccountLink();
  const [linking, setLinking] = useState(false);
  const unlink = useAction(
    async () => {
      await api('/api/auth/security/link/remove', {});
      link.refresh();
    },
    { inline: true },
  );
  return (
    <div className="security-settings">
      <section className="security-sessions" aria-labelledby="account-link-title">
        <div className="security-sessions-heading">
          <h2 id="account-link-title">DSP account</h2>
          {link.data === null && <button onClick={() => setLinking(true)}>Link account</button>}
        </div>
        <ErrorBox message={unlink.error} />
        <DataState data={link.data} error={link.error} retry={link.refresh}>
          {(linked) =>
            linked && (
              <div className="security-row">
                <PersonAvatar name={linked.name} className="account-link-avatar" />
                <div className="security-row-copy">
                  <span>{linked.name}</span>
                  <small>
                    {linked.role && <>{linked.role} · </>}
                    {linked.dspName}
                  </small>
                </div>
                <button
                  className="security-quiet"
                  disabled={unlink.busy}
                  onClick={() => void unlink.run()}
                >
                  Unlink
                </button>
              </div>
            )
          }
        </DataState>
        {linking && (
          <LinkAccountDialog
            close={() => setLinking(false)}
            linked={() => {
              link.refresh();
              setLinking(false);
            }}
          />
        )}
      </section>
    </div>
  );
}
