// Reads wait during a check. Only a failed check warrants an offline notice.
type State = 'online' | 'checking' | 'offline';
let state: State = 'online';

export const connectivity = new EventTarget();
export const connected = () => state === 'online';
export const offline = () => state === 'offline';

export function setConnectivity(next: State) {
  state = next;
  // Live views invalidate their previous requests before page reads resume.
  connectivity.dispatchEvent(new Event('change'));
  if (connected()) connectivity.dispatchEvent(new Event('online'));
}
