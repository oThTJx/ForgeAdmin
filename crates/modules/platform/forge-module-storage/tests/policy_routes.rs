mod support;

use std::sync::Arc;

use forge_admin_runtime::MemoryAuditLog;
use forge_auth::{
    shared_auth, AuthService, MemorySessionStore, MemoryUserDirectory, UserAccount, UserStatus,
};
use forge_kernel::core::AttrMap;
use forge_module_storage::{
    MemoryFileStore, MemoryUploadPolicyStore, SharedStorage, StorageConfig, StorageState,
};
use forge_storage::{MemoryObjectStore, ObjectStoreRegistry};
use http::StatusCode;
use support::{body_json, call, storage_app};

struct Fixture {
    router: axum::Router,
    reader: String,
    writer: String,
    uploader: String,
}

async fn fixture() -> Fixture {
    let users = Arc::new(MemoryUserDirectory::new());
    let sessions = Arc::new(MemorySessionStore::new());
    let service = AuthService::new(users.clone(), sessions);
    let password = service.hash_password("secret").unwrap();
    for (id, permissions) in [
        (
            "reader",
            vec!["storage.policies.read".into(), "storage.access".into()],
        ),
        (
            "writer",
            vec![
                "storage.policies.read".into(),
                "storage.policies.manage".into(),
                "storage.access".into(),
            ],
        ),
        ("uploader", vec!["storage.access".into()]),
    ] {
        users
            .upsert(UserAccount {
                id: id.into(),
                username: id.into(),
                password: password.clone(),
                status: UserStatus::Active,
                permissions,
                perm_version: 1,
                deleted: false,
                attrs: AttrMap::new(),
                allowed_entries: vec![],
                locale: "zh-CN".into(),
            
                is_platform_admin: false,})
            .await
            .unwrap();
    }
    let auth = shared_auth(service);
    let reader = auth.login("reader", "secret").await.unwrap().session_id;
    let writer = auth.login("writer", "secret").await.unwrap().session_id;
    let uploader = auth.login("uploader", "secret").await.unwrap().session_id;
    let registry = Arc::new(ObjectStoreRegistry::single(
        "local",
        "local:test",
        Arc::new(MemoryObjectStore::new(b"object-test-key")),
    ));
    let storage: SharedStorage = Arc::new(StorageState::new(
        StorageConfig {
            absolute_max_upload_bytes: 512 * 1024 * 1024,
            absolute_max_image_pixels: 64_000_000,
        },
        MemoryFileStore::shared(),
        Arc::new(MemoryUploadPolicyStore::seeded()),
        registry,
        b"upload-test-key".to_vec(),
    ));
    let router = storage_app(auth, storage, MemoryAuditLog::shared());
    Fixture {
        router,
        reader,
        writer,
        uploader,
    }
}

#[tokio::test]
async fn policy_settings_require_read_permission() {
    let fx = fixture().await;
    let response = call(
        &fx.router,
        "GET",
        "/admin/files/upload-policy-settings",
        &fx.uploader,
        serde_json::Value::Null,
    )
    .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn capabilities_expose_default_policy_and_format_catalog() {
    let fx = fixture().await;
    let response = call(
        &fx.router,
        "GET",
        "/admin/files/capabilities",
        &fx.reader,
        serde_json::Value::Null,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["default_policy"]["policy_key"], "default");
    assert!(body
        .as_object()
        .map(|object| !object.keys().any(|key| key.ends_with("_exts")))
        .unwrap_or(false));
    assert!(body["format_catalog"]
        .as_array()
        .unwrap()
        .iter()
        .any(|format| format["id"] == "png"));
}

#[tokio::test]
async fn stale_boundary_update_returns_conflict() {
    let fx = fixture().await;
    let response = call(
        &fx.router,
        "PUT",
        "/admin/files/upload-boundary",
        &fx.writer,
        serde_json::json!({
            "expected_revision": 999,
            "max_file_bytes": 1048576,
            "allowed_formats": ["png"],
            "max_image_width": 1024,
            "max_image_height": 1024,
            "max_image_pixels": 1000000,
            "quota_bytes_per_owner": 0,
            "upload_intent_ttl_secs": 900
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
}

#[tokio::test]
async fn writer_can_create_and_disable_a_policy() {
    let fx = fixture().await;
    let create = call(
        &fx.router,
        "POST",
        "/admin/files/upload-policies",
        &fx.writer,
        serde_json::json!({
            "key": "listing-image",
            "name_zh": "商品图",
            "name_en": "Listing image",
            "description_zh": "",
            "description_en": "",
            "enabled": true,
            "overrides": {
                "allowed_formats": ["jpeg", "png"]
            }
        }),
    )
    .await;
    assert_eq!(create.status(), StatusCode::OK);
    let created = body_json(create).await;
    assert_eq!(created["data"]["policy"]["key"], "listing-image");
    assert_eq!(created["data"]["policy"]["revision"], 1);

    let disable = call(
        &fx.router,
        "POST",
        "/admin/files/upload-policies/listing-image/disable",
        &fx.writer,
        serde_json::json!({ "expected_revision": 1 }),
    )
    .await;
    assert_eq!(disable.status(), StatusCode::OK);
    let disabled = body_json(disable).await;
    assert_eq!(disabled["data"]["policy"]["enabled"], false);
}

#[tokio::test]
async fn disabled_policy_may_be_out_of_bounds_without_breaking_policy_settings() {
    let fx = fixture().await;
    let settings = call(
        &fx.router,
        "GET",
        "/admin/files/upload-policy-settings",
        &fx.writer,
        serde_json::Value::Null,
    )
    .await;
    let settings = body_json(settings).await;
    let boundary = &settings["data"]["boundary"];
    let boundary_revision = boundary["revision"].as_u64().unwrap();
    let avatar = settings["data"]["policies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|view| view["policy"]["key"] == "avatar")
        .unwrap();
    let avatar_revision = avatar["policy"]["revision"].as_u64().unwrap();

    let disable = call(
        &fx.router,
        "POST",
        "/admin/files/upload-policies/avatar/disable",
        &fx.writer,
        serde_json::json!({ "expected_revision": avatar_revision }),
    )
    .await;
    assert_eq!(disable.status(), StatusCode::OK);

    let update = call(
        &fx.router,
        "PUT",
        "/admin/files/upload-boundary",
        &fx.writer,
        serde_json::json!({
            "expected_revision": boundary_revision,
            "max_file_bytes": 1024 * 1024,
            "allowed_formats": boundary["allowed_formats"],
            "max_image_width": boundary["max_image_width"],
            "max_image_height": boundary["max_image_height"],
            "max_image_pixels": boundary["max_image_pixels"],
            "quota_bytes_per_owner": boundary["quota_bytes_per_owner"],
            "upload_intent_ttl_secs": boundary["upload_intent_ttl_secs"]
        }),
    )
    .await;
    assert_eq!(update.status(), StatusCode::OK);

    let refreshed = call(
        &fx.router,
        "GET",
        "/admin/files/upload-policy-settings",
        &fx.writer,
        serde_json::Value::Null,
    )
    .await;
    assert_eq!(refreshed.status(), StatusCode::OK);
    let refreshed = body_json(refreshed).await;
    let avatar = refreshed["data"]["policies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|view| view["policy"]["key"] == "avatar")
        .unwrap();
    assert_eq!(avatar["policy"]["enabled"], false);
    assert!(avatar["effective"].is_null());
    assert!(avatar["validation_error"]
        .as_str()
        .unwrap()
        .contains("max_file_bytes"));
}

#[tokio::test]
async fn policy_mutation_rejects_unknown_json_fields_with_bad_request() {
    let fx = fixture().await;
    let response = call(
        &fx.router,
        "POST",
        "/admin/files/upload-policies",
        &fx.writer,
        serde_json::json!({
            "key": "listing-image",
            "name_zh": "商品图",
            "name_en": "Listing image",
            "description_zh": "",
            "description_en": "",
            "enabled": true,
            "overrides": {},
            "unexpected": true
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}
