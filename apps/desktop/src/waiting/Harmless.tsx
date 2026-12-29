import { Component, type ReactNode } from "react";

/** What only keeps the user informed must never take the window down with it. If such a part fails, only that part is gone. */
export class Harmless extends Component<{ children: ReactNode; instead?: ReactNode }, { failed: boolean }> {
  override state = { failed: false };
  static getDerivedStateFromError = () => ({ failed: true });
  override render() { return this.state.failed ? this.props.instead ?? null : this.props.children; }
}
