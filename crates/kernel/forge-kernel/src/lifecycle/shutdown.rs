use super::error::{LifecycleError, LifecycleResult};
use crate::core::Cancellation;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::{Mutex, Notify};

#[derive(Debug, Default, Clone)]
pub struct ShutdownReport {
    pub released_resources: usize,
    pub failed_resources: Vec<String>,
}

/// Ensures shutdown runs once; other callers await the same outcome.
pub struct ShutdownCoordinator {
    started: AtomicBool,
    finished: AtomicBool,
    notify: Notify,
    report: Mutex<Option<LifecycleResult<ShutdownReport>>>,
    cancel: Cancellation,
}

impl ShutdownCoordinator {
    pub fn new() -> Self {
        Self {
            started: AtomicBool::new(false),
            finished: AtomicBool::new(false),
            notify: Notify::new(),
            report: Mutex::new(None),
            cancel: Cancellation::new(),
        }
    }

    pub fn cancellation(&self) -> Cancellation {
        self.cancel.clone()
    }

    pub fn is_finished(&self) -> bool {
        self.finished.load(Ordering::Acquire)
    }

    /// First caller runs `work`; others wait for the stored report.
    pub async fn run_once<F, Fut>(&self, work: F) -> LifecycleResult<ShutdownReport>
    where
        F: FnOnce(Cancellation) -> Fut,
        Fut: std::future::Future<Output = LifecycleResult<ShutdownReport>>,
    {
        if self
            .started
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            self.cancel.cancel();
            let result = work(self.cancel.clone()).await;
            {
                let mut guard = self.report.lock().await;
                *guard = Some(match &result {
                    Ok(r) => Ok(r.clone()),
                    Err(e) => Err(LifecycleError::Message(e.to_string())),
                });
            }
            self.finished.store(true, Ordering::Release);
            self.notify.notify_waiters();
            return result;
        }

        while !self.finished.load(Ordering::Acquire) {
            let notified = self.notify.notified();
            if self.finished.load(Ordering::Acquire) {
                break;
            }
            notified.await;
        }
        let guard = self.report.lock().await;
        match guard.as_ref() {
            Some(Ok(r)) => Ok(r.clone()),
            Some(Err(e)) => Err(LifecycleError::Message(e.to_string())),
            None => Err(LifecycleError::ShutdownFailed),
        }
    }
}

impl Default for ShutdownCoordinator {
    fn default() -> Self {
        Self::new()
    }
}
