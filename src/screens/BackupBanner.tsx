import { useCallback, useEffect, useState } from "react";
import { backupBanner, settingsApi, type BackupStatus } from "../lib/settings";
import { isTauri } from "../lib/invoke";

/**
 * Owner only: shows a warning when the last good backup is old, failed or missing, or a configured USB / synced folder
 * cannot be reached. Silent when everything is fine or the only issue is that all copies are on the data drive. Refreshes every minute and when the scheduler reports a result.
 */
export default function BackupBanner() {
  const [s, setS] = useState<BackupStatus | null>(null);
  const refresh = useCallback(() => { settingsApi.backupStatus().then(setS).catch(() => setS(null)); }, []);
  useEffect(() => {
    refresh();
    const timer = window.setInterval(refresh, 60_000);
    let offs: (() => void)[] = [];
    let gone = false;
    if (isTauri()) {
      void import("@tauri-apps/api/event").then(async ({ listen }) => {
        const u = await Promise.all([listen("backup_failed", refresh), listen("backup_done", refresh)]);
        if (gone) u.forEach((f) => f()); else offs = u;
      });
    }
    return () => { gone = true; window.clearInterval(timer); offs.forEach((f) => f()); };
  }, [refresh]);
  if (!s) return null;
  const sum = backupBanner(s);
  if (!sum) return null;
  // Capsule palette only: a problem is red, a reminder is Deep Navy with a Mint rule. The label word carries the meaning.
  const cls = sum.tone === "danger" ? "bg-danger text-white" : "border-b-2 border-primary bg-nav text-on-nav";
  return <div role={sum.tone === "danger" ? "alert" : "status"} className={`${cls} px-4 py-1.5 text-sm font-bold`}>{sum.tone === "danger" ? "Backup problem" : "Backup reminder"}: {sum.text}</div>;
}
