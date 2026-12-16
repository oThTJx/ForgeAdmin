use std::sync::Arc;

use axum::body::{to_bytes, Body};
use axum::http::{Request, StatusCode};
use forge_admin_runtime::{AuditSink, MemoryAuditLog, SharedAudit};
use forge_auth::{AuthSession, CurrentUser, SessionRecord, UserAccount, UserStatus};
use forge_kernel::core::{AttrMap, Identity};
use forge_model::{ProviderConnection, ProviderCredential, SnapshotStore};
use forge_module_ai::{
    build, owned_admin_paths, AdminPlane, AiBootstrapSeed, AiModuleBuildInput, NoopAiGateway,
    SharedAiGateway,
};
use forge_secret::{credential_vault_ref, MemorySecretStore, SecretStore};
use serde_json::Value;
use tower::ServiceExt;

fn user_with(perms: &[&str]) -> CurrentUser {
    user_with_tenant(perms, None)
}

fn user_with_tenant(perms: &[&str], tenant: Option<&str>) -> CurrentUser {
    let mut attrs = AttrMap::new();
    if let Some(tenant) = tenant {
        attrs.insert("tenant", tenant);
    }
    CurrentUser {
        session_id: "s1".into(),
        user: UserAccount {
            id: "u1".into(),
            username: "admin".into(),
            password: String::new(),
            status: UserStatus::Active,
            permissions: perms.iter().map(|s| (*s).to_string()).collect(),
            perm_version: 1,
            deleted: false,
            attrs: attrs.clone(),
            allowed_entries: vec![],
            locale: "en-US".into(),
        
            is_super_admin: false,},
        identity: Identity {
            user_id: Some("u1".into()),
            entry: None,
            attrs,
            perm_version: 1,
        },
    
        tenant: forge_auth::TenantBinding::single_default(),
            app_key: None,
        product_id: None,
        }
}

fn auth_session(user: &CurrentUser) -> AuthSession {
    AuthSession {
        session: SessionRecord {
            session_id: user.session_id.clone(),
            user_id: user.user.id.clone(),
            permissions: user.user.permissions.clone(),
            perm_version: user.user.perm_version,
            entry_id: None,
            created_at_unix: 0,
            expires_at_unix: None,
            tenant: forge_auth::TenantBinding::single_default(),
            app_key: None,

        product_id: None,

        },
        user: user.user.clone(),
        identity: user.identity.clone(),
    }
}

fn build_input() -> AiModuleBuildInput {
    AiModuleBuildInput {
        secret_store: Arc::new(MemorySecretStore::default()),
        gateway: Arc::new(NoopAiGateway) as SharedAiGateway,
        audit: Arc::new(MemoryAuditLog::new()) as SharedAudit,
        snapshot: SnapshotStore::empty(),
        bootstrap: Some(AiBootstrapSeed::default_seed()),
        plane: None,
        #[cfg(feature = "postgres")]
        store: None,
        credential_pool: None,
        tenant_scoped: false,
    }
}

fn request_with_user(method: &str, uri: &str, user: &CurrentUser, body: Body) -> Request<Body> {
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .header(http::header::CONTENT_TYPE, "application/json")
        .body(body)
        .unwrap();
    req.extensions_mut().insert(auth_session(user));
    req
}

async fn json_body(res: axum::response::Response) -> Value {
    let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

#[tokio::test]
async fn contributed_routes_own_new_admin_paths() {
    let module = build(build_input()).unwrap();
    let contrib = module.contribute().unwrap();
    let joined = contrib
        .protected_routes
        .catalog
        .routes()
        .keys()
        .cloned()
        .collect::<Vec<_>>()
        .join("\n");
    for path in owned_admin_paths() {
        assert!(
            joined.contains(path),
            "missing owned path {path} in:\n{joined}"
        );
    }
}

#[tokio::test]
async fn permission_denial_on_overview() {
    let module = build(build_input()).unwrap();
    let contrib = module.contribute().unwrap();
    let router = contrib.protected_routes.router;

    let anonymous = Request::builder()
        .method("GET")
        .uri("/admin/ai/overview")
        .body(Body::empty())
        .unwrap();
    let res = router.clone().oneshot(anonymous).await.unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

    let denied = user_with(&["orders.read"]);
    let res = router
        .oneshot(request_with_user(
            "GET",
            "/admin/ai/overview",
            &denied,
            Body::empty(),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn overview_ok_with_permission() {
    let module = build(build_input()).unwrap();
    let contrib = module.contribute().unwrap();
    let router = contrib.protected_routes.router;
    let user = user_with(&["ai.connection.read"]);
    let res = router
        .oneshot(request_with_user(
            "GET",
            "/admin/ai/overview",
            &user,
            Body::empty(),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = json_body(res).await;
    assert!(body.get("connections").is_some());
    assert!(body.get("control_plane_version").is_some());
    assert!(body.get("effective_routes").is_some());
    assert!(body.get("effective_ready").is_some());
    assert!(body.get("effective_blocked").is_some());
    assert!(body.get("usage_today").is_none());
    assert!(body.get("budget_spent_micros").is_none());
    assert!(body.get("budget_limit_micros").is_none());
}

#[tokio::test]
async fn credential_list_masks_secrets() {
    let secrets = Arc::new(MemorySecretStore::default());
    let plane = AdminPlane::shared(
        SnapshotStore::empty(),
        Arc::clone(&secrets) as Arc<dyn SecretStore>,
    );
    plane
        .upsert_connection(ProviderConnection {
            id: "openai".into(),
            preset_id: None,
            display_name: "OpenAI".into(),
            base_url: "https://api.openai.com/v1".into(),
            enabled: true,
        })
        .await
        .unwrap();
    plane
        .upsert_credential(
            ProviderCredential {
                id: "k1".into(),
                connection_id: "openai".into(),
                label: "primary".into(),
                secret_ref: credential_vault_ref("k1"),
                priority: 1,
                weight: 1,
                enabled: true,
                limits: Default::default(),
            },
            Some("sk-secret-value".into()),
        )
        .await
        .unwrap();

    let views = plane.list_credentials("openai").await.unwrap();
    let encoded = serde_json::to_string(&views).unwrap();
    assert!(!encoded.contains("sk-secret-value"));
    assert!(encoded.contains("secret_present"));

    // HTTP list path also omits secret material.
    let input = AiModuleBuildInput {
        secret_store: Arc::clone(&secrets) as Arc<dyn SecretStore>,
        gateway: Arc::new(NoopAiGateway) as SharedAiGateway,
        audit: Arc::new(MemoryAuditLog::new()) as SharedAudit,
        snapshot: SnapshotStore::empty(),
        bootstrap: None,
        plane: None,
        #[cfg(feature = "postgres")]
        store: None,
        credential_pool: None,
        tenant_scoped: false,
    };
    // Rebuild plane state into module by contributing after seeding via build bootstrap is empty;
    // drive list through handler by injecting the same plane via a fresh module that shares secrets
    // only — use AdminPlane-backed module by writing credential through HTTP upsert.
    let module = build(input).unwrap();
    let contrib = module.contribute().unwrap();
    let router = contrib.protected_routes.router;
    let writer = user_with(&["ai.connection.write", "ai.connection.read"]);
    let create_conn = serde_json::json!({
        "id": "openai",
        "display_name": "OpenAI",
        "base_url": "https://api.openai.com/v1",
        "enabled": true
    });
    let res = router
        .clone()
        .oneshot(request_with_user(
            "PUT",
            "/admin/ai/connections",
            &writer,
            Body::from(create_conn.to_string()),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let create_cred = serde_json::json!({
        "id": "k1",
        "label": "primary",
        "priority": 1,
        "weight": 1,
        "enabled": true,
        "secret": "sk-secret-value"
    });
    let res = router
        .clone()
        .oneshot(request_with_user(
            "POST",
            "/admin/ai/connections/openai/credentials",
            &writer,
            Body::from(create_cred.to_string()),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let created = json_body(res).await;
    let created_s = created.to_string();
    assert!(!created_s.contains("sk-secret-value"));

    let res = router
        .oneshot(request_with_user(
            "GET",
            "/admin/ai/connections/openai/credentials",
            &writer,
            Body::empty(),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let listed = json_body(res).await.to_string();
    assert!(!listed.contains("sk-secret-value"));
    assert!(listed.contains("secret_present"));
}

#[tokio::test]
async fn write_emits_audit_without_secret_values() {
    let audit = Arc::new(MemoryAuditLog::new());
    let input = AiModuleBuildInput {
        secret_store: Arc::new(MemorySecretStore::default()),
        gateway: Arc::new(NoopAiGateway) as SharedAiGateway,
        audit: Arc::clone(&audit) as SharedAudit,
        snapshot: SnapshotStore::empty(),
        bootstrap: None,
        plane: None,
        #[cfg(feature = "postgres")]
        store: None,
        credential_pool: None,
        tenant_scoped: false,
    };
    let module = build(input).unwrap();
    let contrib = module.contribute().unwrap();
    let router = contrib.protected_routes.router;
    let writer = user_with(&["ai.connection.write", "ai.connection.read"]);

    let create_conn = serde_json::json!({
        "id": "c1",
        "display_name": "Demo",
        "base_url": "https://example.test/v1",
        "enabled": true
    });
    let res = router
        .clone()
        .oneshot(request_with_user(
            "PUT",
            "/admin/ai/connections",
            &writer,
            Body::from(create_conn.to_string()),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let create_cred = serde_json::json!({
        "id": "cred1",
        "label": "primary",
        "secret": "super-secret-key"
    });
    let res = router
        .oneshot(request_with_user(
            "POST",
            "/admin/ai/connections/c1/credentials",
            &writer,
            Body::from(create_cred.to_string()),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let entries = audit.list_recent(20).await;
    assert!(
        entries.iter().any(|e| e.action.contains("credential")),
        "expected credential audit entry, got {entries:?}"
    );
    let blob: String = entries.iter().map(|e| e.to_json().to_string()).collect();
    assert!(!blob.contains("super-secret-key"));
}

#[tokio::test]
async fn route_put_requires_matching_if_match_and_returns_etag() {
    let module = build(build_input()).unwrap();
    let contrib = module.contribute().unwrap();
    let router = contrib.protected_routes.router;
    let user = user_with(&["ai.route.read", "ai.route.write"]);

    let listed = router
        .clone()
        .oneshot(request_with_user(
            "GET",
            "/admin/ai/routes",
            &user,
            Body::empty(),
        ))
        .await
        .unwrap();
    assert_eq!(listed.status(), StatusCode::OK);
    let body = json_body(listed).await;
    let item = body["items"]
        .as_array()
        .and_then(|items| items.first())
        .expect("seeded route");
    let key = item["key"].as_str().expect("route key");
    let uri = format!("/admin/ai/routes/{key}");

    let mut stale = request_with_user("PUT", &uri, &user, Body::from(item.to_string()));
    stale
        .headers_mut()
        .insert("if-match", "\"999999\"".parse().unwrap());
    let res = router.clone().oneshot(stale).await.unwrap();
    assert_eq!(res.status(), StatusCode::CONFLICT);

    let version = item["version"].as_u64().expect("route version");
    let mut ok = request_with_user("PUT", &uri, &user, Body::from(item.to_string()));
    ok.headers_mut()
        .insert("if-match", format!("\"{version}\"").parse().unwrap());
    let res = router.oneshot(ok).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        res.headers().get("etag").and_then(|v| v.to_str().ok()),
        Some(format!("\"{}\"", version + 1).as_str())
    );
}

fn route_body(key: &str, tenant_id: Option<&str>) -> Value {
    let mut body = serde_json::json!({
        "key": key,
        "display_name": key,
        "operation": "chat",
        "targets": [{ "deployment_id": "chat_default", "enabled": true }],
        "version": 1
    });
    if let Some(tenant_id) = tenant_id {
        body["tenant_id"] = Value::String(tenant_id.into());
    }
    body
}

#[tokio::test]
async fn single_clears_client_tenant_multi_stamps_tenant_admin_writes() {
    let mut off = build_input();
    off.tenant_scoped = false;
    let off_module = build(off).unwrap();
    let off_router = off_module.contribute().unwrap().protected_routes.router;
    let writer = user_with(&["ai.route.write", "ai.route.read"]);
    let res = off_router
        .oneshot(request_with_user(
            "POST",
            "/admin/ai/routes",
            &writer,
            Body::from(route_body("tenant.clear.demo", Some("should-be-cleared")).to_string()),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let saved = json_body(res).await;
    assert!(saved["item"]["tenant_id"].is_null());

    let mut on = build_input();
    on.tenant_scoped = true;
    let on_module = build(on).unwrap();
    let on_router = on_module.contribute().unwrap().protected_routes.router;
    let tenant_admin = user_with_tenant(&["ai.route.write", "ai.route.read"], Some("t1"));
    let res = on_router
        .clone()
        .oneshot(request_with_user(
            "POST",
            "/admin/ai/routes",
            &tenant_admin,
            Body::from(route_body("ops.alert", Some("t2")).to_string()),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    let res = on_router
        .clone()
        .oneshot(request_with_user(
            "POST",
            "/admin/ai/routes",
            &tenant_admin,
            Body::from(route_body("ops.alert", Some("t1")).to_string()),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let saved = json_body(res).await;
    assert_eq!(saved["item"]["tenant_id"], "t1");

    let res = on_router
        .oneshot(request_with_user(
            "POST",
            "/admin/ai/routes",
            &tenant_admin,
            Body::from(route_body("ops.global", None).to_string()),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn multi_mode_shared_config_writes_need_platform_admin() {
    let mut on = build_input();
    on.tenant_scoped = true;
    let module = build(on).unwrap();
    let router = module.contribute().unwrap().protected_routes.router;
    let tenant_admin = user_with_tenant(
        &[
            "ai.connection.write",
            "ai.model.write",
            "ai.prompt.write",
            "ai.rate_limit.write",
            "ai.test",
        ],
        Some("t1"),
    );
    let bodies = [
        (
            "/admin/ai/connections",
            serde_json::json!({
                "id": "c1",
                "display_name": "C",
                "base_url": "https://example.test"
            }),
        ),
        (
            "/admin/ai/models",
            serde_json::json!({
                "id": "m1",
                "alias": "m1",
                "connection_id": "openai",
                "upstream_model": "gpt-test",
                "operation": "chat",
                "enabled": true,
                "endpoint": {
                    "adapter_id": "openai_chat",
                    "endpoint_path": "/chat/completions",
                    "method": "post"
                },
                "capabilities": {},
                "billing": { "tokens": { "input_per_million": 1.0, "output_per_million": 2.0 } },
                "conformance": "passed"
            }),
        ),
        (
            "/admin/ai/prompts",
            serde_json::json!({
                "key": "p1",
                "display_name": "P",
                "active_version": null,
                "versions": []
            }),
        ),
        (
            "/admin/ai/rate-limit-policies",
            serde_json::json!({ "id": "r1", "policy": {} }),
        ),
        ("/admin/ai/connections/openai/test", serde_json::json!({})),
        (
            "/admin/ai/connections/openai/discover-models",
            serde_json::json!({}),
        ),
    ];
    for (path, body) in bodies {
        let res = router
            .clone()
            .oneshot(request_with_user(
                "POST",
                path,
                &tenant_admin,
                Body::from(body.to_string()),
            ))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::FORBIDDEN, "path {path}");
    }
}

#[tokio::test]
async fn tenant_override_may_reuse_a_global_route_key() {
    let mut on = build_input();
    on.tenant_scoped = true;
    let module = build(on).unwrap();
    let router = module.contribute().unwrap().protected_routes.router;
    let platform = user_with(&["*", "ai.route.write", "ai.route.read"]);
    let res = router
        .clone()
        .oneshot(request_with_user(
            "POST",
            "/admin/ai/routes",
            &platform,
            Body::from(route_body("ops.shared", None).to_string()),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let tenant_admin = user_with_tenant(&["ai.route.write", "ai.route.read"], Some("t1"));
    let res = router
        .clone()
        .oneshot(request_with_user(
            "POST",
            "/admin/ai/routes",
            &tenant_admin,
            Body::from(route_body("ops.shared", Some("t1")).to_string()),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let saved = json_body(res).await;
    assert_eq!(saved["item"]["tenant_id"], "t1");

    let res = router
        .oneshot(request_with_user(
            "GET",
            "/admin/ai/routes",
            &tenant_admin,
            Body::empty(),
        ))
        .await
        .unwrap();
    let body = json_body(res).await;
    let rows = body["items"].as_array().expect("routes");
    let shared: Vec<&Value> = rows
        .iter()
        .filter(|row| row["key"] == "ops.shared")
        .collect();
    assert_eq!(shared.len(), 2, "{shared:?}");
}

#[tokio::test]
async fn connection_and_model_writes_require_matching_if_match() {
    let module = build(build_input()).unwrap();
    let router = module.contribute().unwrap().protected_routes.router;
    let user = user_with(&[
        "*",
        "ai.connection.read",
        "ai.connection.write",
        "ai.model.read",
        "ai.model.write",
    ]);

    let res = router
        .clone()
        .oneshot(request_with_user(
            "GET",
            "/admin/ai/connections",
            &user,
            Body::empty(),
        ))
        .await
        .unwrap();
    let body = json_body(res).await;
    let conn = body["items"][0].clone();
    assert!(conn["version"].as_u64().is_some(), "{conn}");

    let mut stale = request_with_user(
        "PUT",
        "/admin/ai/connections",
        &user,
        Body::from(conn.to_string()),
    );
    stale
        .headers_mut()
        .insert("if-match", "\"999999\"".parse().unwrap());
    assert_eq!(
        router.clone().oneshot(stale).await.unwrap().status(),
        StatusCode::CONFLICT
    );
    let version = conn["version"].as_u64().unwrap();
    let mut ok = request_with_user(
        "PUT",
        "/admin/ai/connections",
        &user,
        Body::from(conn.to_string()),
    );
    ok.headers_mut()
        .insert("if-match", format!("\"{version}\"").parse().unwrap());
    let res = router.clone().oneshot(ok).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json_body(res).await["version"], version + 1);

    let res = router
        .clone()
        .oneshot(request_with_user(
            "GET",
            "/admin/ai/models",
            &user,
            Body::empty(),
        ))
        .await
        .unwrap();
    let body = json_body(res).await;
    let dep = body["items"][0].clone();
    let version = dep["version"].as_u64().unwrap();
    let mut stale = request_with_user(
        "PUT",
        "/admin/ai/models",
        &user,
        Body::from(dep.to_string()),
    );
    stale
        .headers_mut()
        .insert("if-match", "\"999999\"".parse().unwrap());
    assert_eq!(
        router.clone().oneshot(stale).await.unwrap().status(),
        StatusCode::CONFLICT
    );
    let mut ok = request_with_user(
        "PUT",
        "/admin/ai/models",
        &user,
        Body::from(dep.to_string()),
    );
    ok.headers_mut()
        .insert("if-match", format!("\"{version}\"").parse().unwrap());
    let res = router.oneshot(ok).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json_body(res).await["version"], version + 1);
}
