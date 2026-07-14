import type { ReactNode } from 'react';

export interface ActionBarProps {
  readonly primary?: ReactNode;
  readonly secondary?: ReactNode;
  readonly diagnostics?: ReactNode;
}

/** Footer action row from docs/07 §2: "Primary action | Secondary action | Diagnostics". */
export function ActionBar({ primary, secondary, diagnostics }: ActionBarProps) {
  return (
    <footer className="otx-action-bar">
      <div className="otx-action-bar__group">{primary}</div>
      <div className="otx-action-bar__group">{secondary}</div>
      <div className="otx-action-bar__group otx-action-bar__group--diagnostics">
        {diagnostics}
      </div>
    </footer>
  );
}
