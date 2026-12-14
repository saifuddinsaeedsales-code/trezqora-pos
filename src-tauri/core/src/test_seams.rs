//! Test seams (R0, F-05 deterministic proof). In a normal build every function here is an empty `#[inline(always)]`
//! function that does nothing and is compiled away; the pausing code below exists only under `cfg(test)`.
//! Nothing here reads or writes data.

/// Called once inside `po::AutoPoJob::execute`, in the middle of the heavy read (inside its read transaction).
#[cfg(not(test))]
#[inline(always)]
pub(crate) fn auto_po_read_pause() {}

#[cfg(test)]
pub(crate) use imp::{arm_auto_po_read_pause, auto_po_read_pause, Gate};

/// FBR connector availability (Owner decision 11 Dec 2026). No FBR connector exists in this build, so a normal
/// build answers a constant `false`: no setting, database value or environment variable can change it.
#[cfg(not(test))]
#[inline(always)]
pub(crate) fn fbr_connector_available() -> bool {
    false
}

#[cfg(test)]
pub(crate) use imp::{fbr_connector_available, set_fbr_connector_for_test};

/// EA-05: called by `util::write_durable` right after a file's data was flushed to disk (fsync), before the rename.
#[cfg(not(test))]
#[inline(always)]
pub(crate) fn durable_synced(_path: &std::path::Path) {}

#[cfg(test)]
pub(crate) use imp::{durable_synced, take_durable_synced};

/// EA-06: called with the size of every in-memory buffer the backup write path fills with backup data.
#[cfg(not(test))]
#[inline(always)]
pub(crate) fn backup_buffer(_len: usize) {}

#[cfg(test)]
pub(crate) use imp::{backup_buffer, take_backup_buffer_peak};

#[cfg(test)]
mod imp {
    use std::cell::RefCell;
    use std::sync::{Arc, Condvar, Mutex};
    use std::time::{Duration, Instant};

    /// A one-shot freeze point: the job thread reports `reached` and waits until the test calls `release`.
    #[derive(Default)]
    pub(crate) struct Gate {
        st: Mutex<(bool, bool)>, // (reached, released)
        cv: Condvar,
    }

    impl Gate {
        pub(crate) fn new() -> Arc<Gate> {
            Arc::new(Gate::default())
        }
        /// True once the job is frozen at the pause point.
        pub(crate) fn wait_reached(&self, timeout: Duration) -> bool {
            let g = self.st.lock().unwrap_or_else(|e| e.into_inner());
            let (g, _) = self.cv.wait_timeout_while(g, timeout, |s| !s.0).unwrap_or_else(|e| e.into_inner());
            g.0
        }
        pub(crate) fn release(&self) {
            self.st.lock().unwrap_or_else(|e| e.into_inner()).1 = true;
            self.cv.notify_all();
        }
    }

    thread_local! {
        // Per thread, like ARMED: a test that injects an FBR connector never affects another test.
        static FBR_CONNECTOR: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// Tests only: pretend an FBR connector exists (true) or not (false, the default) on THIS thread.
    pub(crate) fn set_fbr_connector_for_test(on: bool) {
        FBR_CONNECTOR.with(|c| c.set(on));
    }

    pub(crate) fn fbr_connector_available() -> bool {
        FBR_CONNECTOR.with(|c| c.get())
    }

    thread_local! {
        // EA-05: files flushed to disk on THIS thread, so parallel tests never see each other's writes.
        static SYNCED: RefCell<Vec<std::path::PathBuf>> = const { RefCell::new(Vec::new()) };
    }

    thread_local! {
        // EA-06: the largest backup buffer seen on THIS thread.
        static BUF_PEAK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    pub(crate) fn backup_buffer(len: usize) {
        BUF_PEAK.with(|p| p.set(p.get().max(len)));
    }

    /// Tests only: the largest backup buffer on this thread since the last call.
    pub(crate) fn take_backup_buffer_peak() -> usize {
        BUF_PEAK.with(|p| p.replace(0))
    }

    pub(crate) fn durable_synced(path: &std::path::Path) {
        SYNCED.with(|s| s.borrow_mut().push(path.to_path_buf()));
    }

    /// Tests only: the files flushed to disk on this thread since the last call.
    pub(crate) fn take_durable_synced() -> Vec<std::path::PathBuf> {
        SYNCED.with(|s| std::mem::take(&mut *s.borrow_mut()))
    }

    thread_local! {
        // Armed per thread, so tests running in parallel never pause each other's Auto-PO runs.
        static ARMED: RefCell<Option<Arc<Gate>>> = const { RefCell::new(None) };
    }

    /// Arms the pause for the next `execute` on THIS thread only.
    pub(crate) fn arm_auto_po_read_pause(g: Arc<Gate>) {
        ARMED.with(|a| *a.borrow_mut() = Some(g));
    }

    pub(crate) fn auto_po_read_pause() {
        let Some(g) = ARMED.with(|a| a.borrow_mut().take()) else {
            return;
        };
        let mut s = g.st.lock().unwrap_or_else(|e| e.into_inner());
        s.0 = true;
        g.cv.notify_all();
        // Safety net so a broken test can never hang the suite: give up waiting after 120 s.
        let until = Instant::now() + Duration::from_secs(120);
        while !s.1 {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            s = g.cv.wait_timeout(s, left).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}
