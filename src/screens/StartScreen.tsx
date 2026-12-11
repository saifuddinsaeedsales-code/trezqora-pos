import TrezqoraLogo from "../brand/TrezqoraLogo";

/** The checks every start runs in Rust before sign-in is offered (`state::ensure_boot` -> `app::open_app`). */
export const START_CHECKS = ["Licence", "This computer", "Clock", "Database"] as const;

/**
 * Shown from the first frame until Rust answers `app_status` (index.html paints the same screen before any script
 * runs). It has no sign-in field and no button that could skip a check: the sign-in form appears only after every
 * check has passed (boot READY). A failed status read shows the reason and a "Try again" that only asks again.
 */
export default function StartScreen({ error, onRetry }: { error?: string | null; onRetry?: () => void }) {
  return (
    <div data-testid="start-screen" className="flex h-full flex-col items-center justify-center gap-4 p-6 text-center">
      <TrezqoraLogo size="lg" />
      {error ? (
        <div role="alert" className="max-w-md">
          <p className="tz-error mb-3">The system did not answer: {error}</p>
          {onRetry && <button type="button" className="tz-btn tz-btn-secondary" onClick={onRetry}>Try again</button>}
        </div>
      ) : (
        <div role="status" aria-live="polite" className="max-w-md">
          <p className="text-lg font-semibold">Starting TREZQORA…</p>
          <p className="text-sm text-muted">Checking {START_CHECKS.join(", ").toLowerCase()}. Sign-in opens when every check has passed.</p>
        </div>
      )}
    </div>
  );
}
