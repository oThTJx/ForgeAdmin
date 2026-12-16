//! Cross-instance product catalog refresh via Postgres `LISTEN/NOTIFY`.
//!
//! Product writes bump the catalog version and `NOTIFY` the channel. Every
//! instance reloads its `ProductRegistry` snapshot and drops derived shell
//! caches immediately; the resolver's 5s version poll stays as a safety net.

use forge_data_postgres::{ChannelNotify, PgDatabase};
use forge_module_system::{SharedProductRegistry, SharedShellResolver, PRODUCT_CATALOG_CHANNEL};
use std::time::Duration;

const RECONNECT_DELAY: Duration = Duration::from_secs(2);

/// Spawn the listener task. Detached: it lives with the process.
pub fn spawn(db: PgDatabase, registry: SharedProductRegistry, resolver: SharedShellResolver) {
    tokio::spawn(async move {
        loop {
            let mut listener =
                match ChannelNotify::connect(db.pool(), PRODUCT_CATALOG_CHANNEL).await {
                    Ok(listener) => listener,
                    Err(error) => {
                        tracing::warn!(error = %error, "product catalog LISTEN connect failed");
                        tokio::time::sleep(RECONNECT_DELAY).await;
                        continue;
                    }
                };
            tracing::info!("product catalog LISTEN ready");
            loop {
                match listener.recv().await {
                    Ok(_) => match registry.reload_now().await {
                        Ok(()) => {
                            resolver.clear();
                            tracing::info!("product catalog snapshot reloaded from NOTIFY");
                        }
                        Err(error) => {
                            tracing::warn!(error = %error, "product catalog reload failed");
                        }
                    },
                    Err(error) => {
                        tracing::warn!(error = %error, "product catalog LISTEN recv failed");
                        break;
                    }
                }
            }
            tokio::time::sleep(RECONNECT_DELAY).await;
        }
    });
}
