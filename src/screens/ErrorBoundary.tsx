import { Component, type ErrorInfo, type ReactNode } from "react";
import { goHome } from "../store/nav";

/** Readable text for any thrown value (never "[object Object]"). */
export function boundaryText(e: unknown): string {
  if (e instanceof Error && e.message) return e.message;
  if (typeof e === "string" && e) return e;
  return "Unknown error";
}

/**
 * One per module (CP-18): a render error in one screen shows this card instead of blanking the app.
 * The bill, held bills and the session live in the store, so they survive; other screens keep working.
 */
export default class ModuleBoundary extends Component<{ name: string; children: ReactNode }, { error: unknown }> {
  state: { error: unknown } = { error: null };

  static getDerivedStateFromError(error: unknown) {
    return { error };
  }

  componentDidCatch(error: unknown, info: ErrorInfo) {
    console.error(`[TREZQORA] ${this.props.name} failed`, error, info.componentStack);
  }

  render() {
    if (this.state.error === null) return this.props.children;
    return (
      <section role="alert" className="tz-section mx-auto mt-8 max-w-xl space-y-3">
        <p className="tz-alert tz-alert-danger"><b>Screen error</b><span aria-hidden="true">·</span><span>{this.props.name} could not be shown.</span></p>
        <p className="text-sm">{boundaryText(this.state.error)}</p>
        <p className="text-sm text-muted">Nothing was posted by this error. The bill in progress and other screens are safe.</p>
        <div className="flex gap-2">
          <button type="button" className="tz-btn tz-btn-primary" onClick={() => this.setState({ error: null })}>Try again</button>
          <button type="button" className="tz-btn tz-btn-secondary" onClick={() => goHome()}>Front page</button>
        </div>
      </section>
    );
  }
}
