//! Host service construction without binding a TCP listener.

use forge_admin_runtime::{AdminRuntime, PermissionPolicy};
use forge_admin_server::config::AppConfig;
use forge_admin_server::host::{self, HostBuildInput};
use forge_admin_server::migrations;
use forge_admin_storage::StorageConfig;
use forge_data_postgres::PgDatabase;
use forge_kernel::runtime::ProcessRole;
use forge_web::HttpListenConfig;
use std::net::TcpListener;
use std::sync::Arc;
use std::time::Duration;

fn test_config(database_url: String, port: u16) -> AppConfig {
    AppConfig {
        database_url,
        listen: HttpListenConfig::new("127.0.0.1", port),
        admin_password: "ForgeHarness-Test-Only-9f3a!".into(),
        storage: StorageConfig {
            root: std::env::temp_dir().join("forge-host-bindings"),
            max_bytes: 1024 * 1024,
            allowed_exts: vec!["txt".into()],
        },
        trust_forwarded: false,
        otlp_endpoint: None,
        session_ttl: Duration::from_secs(60),
        captcha_required: false,
        redis_url: None,
        metrics_token: None,
        expose_docs: false,
        process_role: ProcessRole::Api,
        public_url: None,
    }
}

#[tokio::test]
async fn host_build_constructs_runtime_without_tcp_bind() {
    let Ok(database_url) = std::env::var("FORGE_DATABASE_URL") else {
        eprintln!("skipping live host::build: FORGE_DATABASE_URL not set");
        return;
    };
    if database_url.trim().is_empty() {
        eprintln!("skipping live host::build: FORGE_DATABASE_URL is empty");
        return;
    }

    // Reserve an ephemeral port, then release it so build must not claim it.
    let probe = TcpListener::bind("127.0.0.1:0").expect("reserve probe port");
    let port = probe.local_addr().expect("probe addr").port();
    drop(probe);

    let config = test_config(database_url, port);
    let database = PgDatabase::connect(&config.database_url)
        .await
        .expect("connect Postgres for host_bindings");
    migrations::run(&database)
        .await
        .expect("migrations for host_bindings");

    let built = host::build(HostBuildInput {
        config,
        database,
    })
    .await
    .expect("host::build");

    assert!(
        !built.router.routes().is_empty(),
        "assembled router metadata must be non-empty"
    );

    let admin_di = built
        .container
        .resolve::<Arc<AdminRuntime<PermissionPolicy>>>()
        .await
        .expect("AdminRuntime registered in container");
    assert!(Arc::ptr_eq(&built.admin, admin_di.as_ref()));

    // If build bound the listen port, reclaiming it would fail.
    TcpListener::bind(("127.0.0.1", port))
        .expect("listen port must remain unbound after host::build");

    built.runtime_roles.cancel_all();
}
