//! Fail closed when bootstrap / invite requires a password change (design §4.3).

use axum::extract::Request;
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde_json::json;

const ALLOWED: &[&str] = &["/auth/me", "/auth/change-password", "/auth/logout"];

fn password_change_required() -> Response {
    (
        StatusCode::FORBIDDEN,
        axum::Json(json!({ "code": "password_change_required" })),
    )
        .into_response()
}

fn pending_activation(user: &forge_auth::UserAccount) -> bool {
    matches!(
        user.attrs.get("pending_activation").map(str::trim),
        Some("1" | "true" | "yes")
    )
}

fn must_change(user: &forge_auth::UserAccount) -> bool {
    matches!(
        user.attrs.get("must_change_password").map(str::trim),
        Some("1" | "true" | "yes")
    )
}

/// Block protected admin APIs until the actor clears `must_change_password`.
pub async fn password_change_layer(request: Request, next: Next) -> Response {
    let path = request.uri().path();
    if ALLOWED.iter().any(|allowed| *allowed == path) {
        return next.run(request).await;
    }
    let Some(session) = request.extensions().get::<forge_auth::AuthSession>() else {
        return next.run(request).await;
    };
    let user = forge_auth::CurrentUser::from_auth_session(session);
    if pending_activation(&user.user) {
        return (
            StatusCode::FORBIDDEN,
            axum::Json(json!({ "code": "account_not_activated" })),
        )
            .into_response();
    }
    if must_change(&user.user) {
        return password_change_required();
    }
    next.run(request).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::middleware;
    use axum::routing::get;
    use axum::Router;
    use forge_auth::{AuthSession, SessionRecord, TenantBinding, UserAccount, UserStatus};
    use forge_kernel::core::{AttrMap, Identity};
    use tower::ServiceExt;

    fn session_with_force(force: bool) -> AuthSession {
        let mut attrs = AttrMap::new();
        if force {
            attrs.insert("must_change_password", "true");
        }
        AuthSession {
            session: SessionRecord::build(
                "s1",
                "u1",
                vec![],
                1,
                Some("admin".into()),
                0,
                None,
                TenantBinding::tenant("default"),
                None,
            )
            .expect("session"),
            user: UserAccount {
                id: "u1".into(),
                username: "u1".into(),
                password: "x".into(),
                status: UserStatus::Active,
                permissions: vec![],
                perm_version: 1,
                deleted: false,
                attrs,
                allowed_entries: vec![],
                locale: "en-US".into(),
                is_super_admin: false,
            },
            identity: Identity::default(),
        }
    }

    async fn body_code(resp: Response) -> String {
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .expect("body");
        let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap_or_default();
        value["code"].as_str().unwrap_or("").to_string()
    }

    #[tokio::test]
    async fn blocks_admin_when_force_change_set() {
        let app = Router::new()
            .route("/admin/users", get(|| async { "ok" }))
            .route("/auth/me", get(|| async { "me" }))
            .layer(middleware::from_fn(password_change_layer));
        let mut req = Request::builder()
            .uri("/admin/users")
            .body(Body::empty())
            .unwrap();
        req.extensions_mut().insert(session_with_force(true));
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
        assert_eq!(body_code(resp).await, "password_change_required");

        let mut ok = Request::builder()
            .uri("/auth/me")
            .body(Body::empty())
            .unwrap();
        ok.extensions_mut().insert(session_with_force(true));
        let resp = app.oneshot(ok).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn allows_admin_when_flag_clear() {
        let app = Router::new()
            .route("/admin/users", get(|| async { "ok" }))
            .layer(middleware::from_fn(password_change_layer));
        let mut req = Request::builder()
            .uri("/admin/users")
            .body(Body::empty())
            .unwrap();
        req.extensions_mut().insert(session_with_force(false));
        let resp = app.oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
    }
}
