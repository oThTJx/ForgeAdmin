//! Tracing installation and shutdown signal.
//!
//! Part of the library harness surface (`forge_admin_server::obs`).

use crate::config::AppConfig;

/// fmt by default; OTLP when built with `--features otel` and an endpoint is set.
pub fn install_observability(config: &AppConfig) {
    let _ = config.otlp_endpoint.as_deref();
    #[cfg(feature = "otel")]
    if let Some(endpoint) = &config.otlp_endpoint {
        match forge_obs::install_otlp(endpoint) {
            Ok(()) => return,
            Err(e) => eprintln!("OTLP init failed ({e}); falling back to fmt"),
        }
    }
    forge_obs::install_fmt();
}

/// Ctrl-C or SIGTERM (Unix) — triggers graceful shutdown.
pub async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let terminate = async {
            match signal(SignalKind::terminate()) {
                Ok(mut sig) => {
                    sig.recv().await;
                }
                Err(_) => std::future::pending::<()>().await,
            }
        };
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = terminate => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}
