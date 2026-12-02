//! Forge Admin host binary — config/env failure reporting and process exit.

use forge_admin_server::{app, config};

#[tokio::main]
async fn main() {
    let config = config::AppConfig::from_env().unwrap_or_else(|e| {
        eprintln!("config error: {e}");
        std::process::exit(1);
    });
    if let Err(e) = app::run(config).await {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
