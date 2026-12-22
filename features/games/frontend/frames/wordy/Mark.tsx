import { Check, Circle, Minus } from 'lucide-react';
import type { WordyMark } from '../../../api/generated/WordyMark.js';

export function Mark({ mark }: { mark?: WordyMark }) {
  if (!mark) return null;
  const Icon = { right: Check, elsewhere: Circle, absent: Minus }[mark];
  return <Icon className="wordy-mark" aria-hidden="true" strokeWidth={3} />;
}
