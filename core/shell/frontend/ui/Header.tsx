import type { ReactNode } from 'react';
import { MenuButton, useHoldsMenu } from './MenuButton.js';

/** A page's heading: its title, and what it offers beside it. On a narrow screen it takes the
 * place of the app's bar, the button that opens the sidebar before its title (layout.css). */
export function Header({ title, children }: { title: ReactNode; children?: ReactNode }) {
  useHoldsMenu();
  return (
    <div className="page-heading bar-heading">
      <MenuButton />
      <div>
        <h1>{title}</h1>
      </div>
      <div className="heading-actions">{children}</div>
    </div>
  );
}
