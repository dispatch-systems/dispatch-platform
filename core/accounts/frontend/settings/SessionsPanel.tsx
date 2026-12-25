import { useState } from 'react';
import { Clock3 } from 'lucide-react';
import { useAccountSessions } from '../../api/client.js';
import { api } from '../../../shell/frontend/runtime/api.js';
import { dropUnfinishedOf } from '../../../shell/frontend/runtime/unfinished.js';
import { useAction } from '../../../shell/frontend/runtime/useAction.js';
import { time, deviceTimezone } from '../../../shell/frontend/lib/format.js';
import { ConfirmDialog, DataState, ErrorBox } from '../../../shell/frontend/ui/index.js';

export function SessionsPanel({ userId }: { userId: string }) {
  const sessions = useAccountSessions();
  const [signOutAll, setSignOutAll] = useState(false);
  const action = useAction(
    async (route: string) => {
      await api(route, {});
      sessions.refresh();
    },
    { inline: true },
  );
  const all = useAction(async () => {
    await api('/api/auth/security/sessions/revoke-all', {});
    dropUnfinishedOf(userId);
    window.dispatchEvent(new Event('dispatch-signed-out'));
  });
  return (
    <section className="security-sessions" aria-labelledby="security-sessions-title">
      <div className="security-sessions-heading">
        <h2 id="security-sessions-title">Sessions</h2>
        {sessions.data?.some((item) => !item.current) && (
          <button
            disabled={action.busy}
            onClick={() => void action.run('/api/auth/security/sessions/revoke-others')}
          >
            Sign out others
          </button>
        )}
      </div>
      <ErrorBox message={action.error} />
      <DataState data={sessions.data} error={sessions.error} retry={sessions.refresh}>
        {(items) => (
          <div className="security-session-list">
            {items
              .toSorted((a, b) => Number(b.current) - Number(a.current))
              .map((session) => (
                <div className="security-row" key={session.id}>
                  <Clock3 size={18} aria-hidden="true" />
                  <div className="security-row-copy">
                    <span>{session.current ? 'This session' : 'Other session'}</span>
                    <small>
                      {session.device && <>{session.device} · </>}
                      Signed in {time(new Date(session.createdAt).toISOString(), deviceTimezone())}
                    </small>
                  </div>
                  {session.current ? (
                    <span className="security-tag security-current">Current</span>
                  ) : (
                    <button
                      className="security-quiet"
                      disabled={action.busy}
                      onClick={() =>
                        void action.run(`/api/auth/security/sessions/${session.id}/revoke`)
                      }
                    >
                      Sign out
                    </button>
                  )}
                </div>
              ))}
          </div>
        )}
      </DataState>
      <div className="security-sessions-footer">
        <button className="security-quiet danger" onClick={() => setSignOutAll(true)}>
          Sign out all sessions
        </button>
      </div>
      {signOutAll && (
        <ConfirmDialog
          title="Sign out all sessions?"
          confirm="Sign out all"
          tone="danger"
          busy={all.busy}
          onCancel={() => {
            if (!all.busy) setSignOutAll(false);
          }}
          onConfirm={() => void all.run()}
        >
          This includes the session you’re using now.
        </ConfirmDialog>
      )}
    </section>
  );
}
