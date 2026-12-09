//! Scheduled backups (R0, F-04). One background worker checks once a minute whether a backup is due; the decision and
//! the backup itself live in `trezqora-core` (`backup_sched`, `backup`) and are unit-tested there.
//! Rules that keep it away from billing: it never waits for the application lock (`try_lock`: if the POS holds it, the
//! worker simply tries again next minute); the lock is held only to decide/prepare and to record; the snapshot, the
//! file writes and the read-back run on this worker's own thread over a read-only connection. Failures are logged
//! (`backup_logs`, chained `BACKUP_FAILED` audit row) and reported to the UI; retention never removes the newest
//! verified backup.
use crate::state::{AppState, Boot};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use trezqora_core::backup_sched::Due;

/// Let the application finish starting (licence, anchors, LAN) before the first check.
const FIRST_CHECK_AFTER: Duration = Duration::from_secs(90);
const CHECK_EVERY: Duration = Duration::from_secs(60);

pub fn spawn_worker(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST_CHECK_AFTER).await;
        loop {
            let h = app.clone();
            let _ = tauri::async_runtime::spawn_blocking(move || tick(&h)).await;
            tokio::time::sleep(CHECK_EVERY).await;
        }
    });
}

fn report(app: &AppHandle, error: Option<String>) {
    match error {
        Some(e) => {
            let _ = app.emit("backup_failed", serde_json::json!({ "error": e }));
        }
        None => {
            let _ = app.emit("backup_done", serde_json::json!({ "ok": true }));
        }
    }
}

fn tick(app: &AppHandle) {
    let state = app.state::<AppState>();
    let job = {
        // Never queue behind the counter: if the lock is busy, skip this minute.
        let Ok(g) = state.0.try_lock() else { return };
        if g.boot != Boot::Ready {
            return;
        }
        let Some(ctx) = g.ctx.as_ref() else { return };
        match ctx.backup_due(&g.clock) {
            Ok(Due::Run(_)) => {}
            _ => return,
        }
        match ctx.prepare_backup("SCHEDULED", &g.clock) {
            Ok(job) => job,
            Err(e) => {
                drop(g);
                report(app, Some(e.to_string()));
                return;
            }
        }
    };
    let outcomes = job.execute();
    let failure = {
        let Ok(g) = state.0.lock() else { return };
        let Some(ctx) = g.ctx.as_ref() else { return };
        match ctx.finish_backup(&job, &outcomes, &g.clock) {
            Err(e) => Some(e.to_string()),
            Ok(_) => {
                let errors: Vec<String> = outcomes
                    .iter()
                    .filter(|o| !o.ok)
                    .map(|o| format!("{}: {}", o.layer, o.error))
                    .collect();
                (!errors.is_empty()).then(|| errors.join("; "))
            }
        }
    };
    report(app, failure);
}
