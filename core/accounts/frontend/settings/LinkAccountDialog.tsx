import { useState } from 'react';
import { useDsps } from '../../api/client.js';
import { ApiError, api } from '../../../shell/frontend/runtime/api.js';
import { useAction } from '../../../shell/frontend/runtime/useAction.js';
import { DataState, ErrorBox, Modal } from '../../../shell/frontend/ui/index.js';

// What linking refuses with, where the words aren't the sign-in's own.
const refusals: Record<string, string> = {
  authenticator_required:
    'This account signs in with a passkey. Add an authenticator app to it, then link it.',
  account_linked_elsewhere: 'This account is linked to another platform owner.',
  account_already_linked: 'You already have a linked account. Unlink it first.',
};

/**
 * Links the platform owner to their own account at a DSP, proved theirs by its sign-in: its
 * email and password, and its authenticator app's code once the server asks for one.
 */
export function LinkAccountDialog({ close, linked }: { close: () => void; linked: () => void }) {
  const dsps = useDsps();
  const [coded, setCoded] = useState(false);
  const action = useAction(
    async (form: FormData) => {
      try {
        await api('/api/auth/security/link/add', {
          dspId: form.get('dsp'),
          email: form.get('email'),
          password: form.get('password'),
          ...(coded ? { code: form.get('code') } : {}),
        });
      } catch (error) {
        const code = error instanceof ApiError ? error.code : '';
        if (code === 'authenticator_code_required') return setCoded(true);
        throw refusals[code] ? new Error(refusals[code]) : error;
      }
      linked();
    },
    { inline: true },
  );
  return (
    <Modal title="Link account" onClose={close} dismissible={!action.busy}>
      <DataState data={dsps.data} error={dsps.error} retry={dsps.refresh}>
        {(list) => (
          <form
            className="security-form"
            onSubmit={(event) => {
              event.preventDefault();
              void action.run(new FormData(event.currentTarget));
            }}
          >
            <label>
              DSP
              <select name="dsp" required disabled={action.busy}>
                {list.map((dsp) => (
                  <option key={dsp.id} value={dsp.id}>
                    {dsp.name}
                  </option>
                ))}
              </select>
            </label>
            <label>
              Email
              <input
                name="email"
                type="email"
                autoComplete="off"
                maxLength={254}
                required
                disabled={action.busy}
              />
            </label>
            <label>
              Password
              <input
                name="password"
                type="password"
                autoComplete="off"
                maxLength={128}
                required
                disabled={action.busy}
              />
            </label>
            {coded && (
              <label>
                Authenticator code
                <input
                  name="code"
                  inputMode="numeric"
                  autoComplete="one-time-code"
                  pattern="[0-9]{6}"
                  maxLength={6}
                  required
                  autoFocus
                  disabled={action.busy}
                />
              </label>
            )}
            <ErrorBox message={action.error} />
            <div className="form-actions">
              <button type="submit" className="primary" disabled={action.busy}>
                {action.busy ? 'Linking…' : 'Link'}
              </button>
              <button
                type="button"
                className="security-quiet"
                disabled={action.busy}
                onClick={close}
              >
                Cancel
              </button>
            </div>
          </form>
        )}
      </DataState>
    </Modal>
  );
}
