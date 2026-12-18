//! W7-3 leftover: the host rate-limit middleware really returns 429 and keys
//! the budget per actor, not globally.

use axum::body::to_bytes;
use axum::extract::Extension;
use axum::routing::get;
use axum::{middleware, Router};
use forge_admin_server::wiring::rate_limit::{install_from_rpm, product_rate_limit_middleware};
use forge_auth::{CurrentUser, TenantBinding, UserAccount, UserStatus};
use forge_kernel::core::{AttrMap, Identity};
use tower::ServiceExt;

fn actor(id: &str) -> CurrentUser {
    CurrentUser {
        session_id: format!("sid-{id}"),
        user: UserAccount {
            id: id.into(),
            username: id.into(),
            password: "x".into(),
            status: UserStatus::Active,
            permissions: vec!["system.user.access".into()],
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new(),
            allowed_entries: vec![],
            locale: "en-US".into(),
            is_super_admin: false,
        },
        identity: Identity::default(),
        tenant: TenantBinding::single_default(),
        product_id: None,
        effective_permissions: None,
    }
}

fn app_for(user: CurrentUser) -> Router {
    Router::new()
        .route("/ping", get(|| async { "ok" }))
        .layer(middleware::from_fn(product_rate_limit_middleware))
        .layer(Extension(user))
}

async fn hit(app: Router) -> u16 {
    let response = app
        .oneshot(
            axum::http::Request::builder()
                .uri("/ping")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status().as_u16();
    let _ = to_bytes(response.into_body(), 1024).await;
    status
}

#[tokio::test]
async fn over_budget_requests_get_429_per_actor() {
    install_from_rpm(2);
    // Each call needs its own router copy (oneshot consumes it).
    let mut statuses = Vec::new();
    for _ in 0..3 {
        statuses.push(hit(app_for(actor("limited-user"))).await);
    }
    assert_eq!(statuses, vec![200, 200, 429]);

    // A different actor keeps its own budget.
    assert_eq!(hit(app_for(actor("other-user"))).await, 200);
}
