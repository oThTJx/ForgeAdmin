//! RoleRuntime joins background tasks on shutdown (Plan 0 Task 9).

use forge_admin_server::runtime::{RoleRuntime, ShutdownReport};
use forge_kernel::core::Cancellation;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[tokio::test]
async fn shutdown_cancels_and_joins_worker_like_task() {
    let cancel = Cancellation::new();
    let seen = Arc::new(AtomicBool::new(false));
    let seen_task = seen.clone();
    let cancel_task = cancel.clone();
    let handle = tokio::spawn(async move {
        cancel_task.cancelled().await;
        seen_task.store(true, Ordering::SeqCst);
    });

    let mut roles = RoleRuntime {
        worker: Some((cancel, handle)),
        ..Default::default()
    };
    let report = roles.shutdown(Duration::from_secs(1)).await;
    assert_eq!(
        report,
        ShutdownReport {
            joined: 1,
            timed_out: vec![],
        }
    );
    assert!(seen.load(Ordering::SeqCst), "cancellation must be observed");
    assert!(roles.worker.is_none());
}

#[tokio::test]
async fn shutdown_reports_timeout_without_panicking() {
    let cancel = Cancellation::new();
    let handle = tokio::spawn(async {
        // Ignore cancellation: simulate a stuck role task.
        std::future::pending::<()>().await;
    });

    let mut roles = RoleRuntime {
        outbox: Some((cancel, handle)),
        ..Default::default()
    };
    let report = roles.shutdown(Duration::from_millis(50)).await;
    assert_eq!(report.joined, 0);
    assert_eq!(report.timed_out, vec!["outbox"]);
}
