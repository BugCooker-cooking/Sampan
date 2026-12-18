import type { ReactNode } from "react";

export function PanelHeader({ title, children }: { title: string; children?: ReactNode }) {
  return (
    <header className="panel-header">
      <h2>{title}</h2>
      <div className="tools">{children}</div>
    </header>
  );
}
