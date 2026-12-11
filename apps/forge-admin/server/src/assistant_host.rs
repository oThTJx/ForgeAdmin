//! Background assistant roles: lease recovery poll + `LISTEN assistant_run_wake`.

#![cfg(feature = "module-assistant")]

use std::sync::Arc;
use std::time::Duration;

use forge_data_postgres::PgDatabase;
use forge_kernel::core::Cancellation;
use forge_module_assistant::AssistantRuntimeSlot;
use tokio::sync::Semaphore;

use crate::runtime::RoleRuntime;

const RECOVERY_IDLE: Duration = Duration::from_secs(30);
const LISTEN_RECONNECT: Duration = Duration::from_secs(5);
const WAKE_CHANNEL: &str = "assistant_run_wake";
const WAKE_CONCURRENCY: usize = 4;

/// Start recovery poll and wake LISTEN; both join on [`RoleRuntime::shutdown`].
pub fn start(db: PgDatabase, slot: AssistantRuntimeSlot, roles: &mut RoleRuntime) {
    start_recovery(slot.clone(), roles);
    start_wake(db, slot, roles);
}

fn start_recovery(slot: AssistantRuntimeSlot, roles: &mut RoleRuntime) {
    let cancel = Cancellation::new();
    let cancel_loop = cancel.clone();
    let handle = tokio::spawn(async move {
        loop {
            if cancel_loop.is_cancelled() {
                break;
            }
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            match slot.recover_tick(now).await {
                Ok(report)
                    if report.expired_leases > 0
                        || report.unknown_effects > 0
                        || report.interrupted_attempts > 0
                        || !report.resumable.is_empty() =>
                {
                    tracing::info!(
                        expired_leases = report.expired_leases,
                        unknown_effects = report.unknown_effects,
                        interrupted_attempts = report.interrupted_attempts,
                        resumable = report.resumable.len(),
                        "assistant recovery tick"
                    );
                }
                Ok(_) => {}
                Err(err) => tracing::warn!(error = %err, "assistant recovery tick failed"),
            }
            tokio::select! {
                _ = cancel_loop.cancelled() => break,
                _ = tokio::time::sleep(RECOVERY_IDLE) => {}
            }
        }
    });
    roles.assistant_recovery = Some((cancel, handle));
    tracing::info!("process role: assistant recovery started");
}

fn start_wake(db: PgDatabase, slot: AssistantRuntimeSlot, roles: &mut RoleRuntime) {
    let cancel = Cancellation::new();
    let cancel_loop = cancel.clone();
    let pid = std::process::id();
    let wake_limit = Arc::new(Semaphore::new(WAKE_CONCURRENCY));
    let handle = tokio::spawn(async move {
        loop {
            if cancel_loop.is_cancelled() {
                break;
            }
            let mut listener =
                match forge_data_postgres::ChannelNotify::connect(db.pool(), WAKE_CHANNEL).await {
                    Ok(l) => l,
                    Err(err) => {
                        tracing::warn!(error = %err, "assistant wake LISTEN connect failed");
                        tokio::select! {
                            _ = cancel_loop.cancelled() => break,
                            _ = tokio::time::sleep(LISTEN_RECONNECT) => continue,
                        }
                    }
                };
            tracing::info!("process role: assistant wake LISTEN ready");
            loop {
                tokio::select! {
                    _ = cancel_loop.cancelled() => return,
                    msg = listener.recv() => {
                        match msg {
                            Ok(run_id) if !run_id.trim().is_empty() => {
                                let run_id = run_id.trim().to_string();
                                // Same owner format as recovery so callers do not fight.
                                let owner = format!("recovery:{pid}:{run_id}");
                                let slot = slot.clone();
                                let permit = match wake_limit.clone().acquire_owned().await {
                                    Ok(p) => p,
                                    Err(_) => break,
                                };
                                tokio::spawn(async move {
                                    let _permit = permit;
                                    if let Err(err) = slot.wake_run(&run_id, &owner).await {
                                        tracing::debug!(
                                            run_id = %run_id,
                                            error = %err,
                                            "assistant wake resume skipped"
                                        );
                                    }
                                });
                            }
                            Ok(_) => {}
                            Err(err) => {
                                tracing::warn!(error = %err, "assistant wake LISTEN recv failed");
                                break;
                            }
                        }
                    }
                }
            }
            tokio::select! {
                _ = cancel_loop.cancelled() => break,
                _ = tokio::time::sleep(LISTEN_RECONNECT) => {}
            }
        }
    });
    roles.assistant_wake = Some((cancel, handle));
    tracing::info!("process role: assistant wake started");
}
