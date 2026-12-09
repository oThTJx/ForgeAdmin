//! Host service construction without binding a TCP listener.

use forge_admin_runtime::{AdminRuntime, PermissionPolicy};
use forge_admin_server::config::AppConfig;
use forge_admin_server::database::migrations;
use forge_admin_server::host::{self, HostBuildInput};
use forge_data_postgres::PgDatabase;
use std::net::TcpListener;
use std::sync::Arc;
use tower::ServiceExt;

#[tokio::test]
async fn host_build_seeds_local_storage_and_mounts_public_upload() {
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

    let mut config = AppConfig::for_test(database_url);
    config.listen = forge_web_axum::HttpListenConfig::new("127.0.0.1", port);
    let database = PgDatabase::connect(config.database_url.as_deref().expect("test database_url"))
        .await
        .expect("connect Postgres for host_bindings");
    migrations::run(&database)
        .await
        .expect("migrations for host_bindings");

    let built = host::build(HostBuildInput {
        config,
        database: database.clone(),
    })
    .await
    .expect("host::build");

    let response = built
        .router
        .clone()
        .oneshot(
            http::Request::builder()
                .uri("/health")
                .body(axum::body::Body::empty())
                .expect("health request"),
        )
        .await
        .expect("assembled router response");
    assert_eq!(response.status(), http::StatusCode::OK);

    let local_provider: (String, bool) = sqlx::query_as(
        "SELECT kind, enabled FROM forge_integration_connections WHERE provider_key = 'local'",
    )
    .fetch_one(database.pool())
    .await
    .expect("local storage provider seeded");
    assert_eq!(local_provider, ("storage".into(), true));

    let upload = built
        .router
        .clone()
        .oneshot(
            http::Request::builder()
                .method("PUT")
                .uri("/files/upload?token=invalid")
                .header(http::header::CONTENT_TYPE, "text/plain")
                .body(axum::body::Body::from("x"))
                .expect("upload request"),
        )
        .await
        .expect("upload response");
    assert_eq!(
        upload.status(),
        http::StatusCode::BAD_REQUEST,
        "public local upload route must reach token validation without a session"
    );

    let _admin: Arc<AdminRuntime<PermissionPolicy>> = Arc::clone(&built.admin);

    // If build bound the listen port, reclaiming it would fail.
    let reclaim = TcpListener::bind(format!("127.0.0.1:{port}"));
    assert!(reclaim.is_ok(), "host::build must not bind the listen port");
}
