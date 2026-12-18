//! Dual-scoped connection vault + capability surface menu contract.

use forge_admin_runtime::MenuSurface;
use forge_module_integrations::{
    contributed_menu_seeds, ConnectionScope, ConnectionStore, MemoryConnectionStore, MODULE_ID,
};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

fn store() -> MemoryConnectionStore {
    MemoryConnectionStore::with_pepper(b"dual-scope-pepper").unwrap()
}

fn deployment() -> ConnectionScope {
    ConnectionScope::Deployment
}

fn tenant(id: &str) -> ConnectionScope {
    ConnectionScope::tenant(id).unwrap()
}

#[tokio::test]
async fn deployment_and_tenant_scopes_are_isolated_with_no_cross_scope_fallback() {
    let store = store();
    let a = tenant("tenant-a");
    let b = tenant("tenant-b");

    let dep = store
        .upsert(
            &deployment(),
            "smtp",
            "email",
            true,
            json!({ "host": "deployment.example" }),
            BTreeMap::from([("password".into(), Some("dep-secret".into()))]),
        )
        .await
        .unwrap();
    let row_a = store
        .upsert(
            &a,
            "smtp",
            "email",
            true,
            json!({ "host": "tenant-a.example" }),
            BTreeMap::from([("password".into(), Some("a-secret".into()))]),
        )
        .await
        .unwrap();
    let row_b = store
        .upsert(
            &b,
            "smtp",
            "email",
            true,
            json!({ "host": "tenant-b.example" }),
            BTreeMap::from([("password".into(), Some("b-secret".into()))]),
        )
        .await
        .unwrap();

    assert_eq!(dep.data_scope, "deployment");
    assert!(dep.tenant_id.is_none());
    assert_eq!(row_a.data_scope, "tenant");
    assert_eq!(row_a.tenant_id.as_deref(), Some("tenant-a"));
    assert_eq!(row_b.tenant_id.as_deref(), Some("tenant-b"));

    // list only reads rows of the requested scope (same provider_key allowed per scope)
    let dep_rows = store.list(&deployment()).await.unwrap();
    assert_eq!(dep_rows.len(), 1);
    assert_eq!(dep_rows[0].config_json["host"], json!("deployment.example"));
    let a_rows = store.list(&a).await.unwrap();
    assert_eq!(a_rows.len(), 1);
    assert_eq!(a_rows[0].config_json["host"], json!("tenant-a.example"));
    let b_rows = store.list(&b).await.unwrap();
    assert_eq!(b_rows.len(), 1);
    assert_eq!(b_rows[0].config_json["host"], json!("tenant-b.example"));

    // get only resolves within scope
    let dep_get = store.get(&deployment(), "smtp").await.unwrap().unwrap();
    assert_eq!(dep_get.config_json["host"], json!("deployment.example"));
    let a_get = store.get(&a, "smtp").await.unwrap().unwrap();
    assert_eq!(a_get.config_json["host"], json!("tenant-a.example"));

    // deployment-only provider never falls back into tenant scopes
    store
        .upsert(
            &deployment(),
            "s3",
            "storage",
            false,
            json!({ "bucket": "platform" }),
            BTreeMap::new(),
        )
        .await
        .unwrap();
    assert!(store.get(&a, "s3").await.unwrap().is_none());
    assert!(store.get(&b, "s3").await.unwrap().is_none());
    assert!(store
        .list(&a)
        .await
        .unwrap()
        .iter()
        .all(|r| r.provider_key == "smtp"));

    // secrets are scope-bound
    assert_eq!(
        store
            .secret(&deployment(), "smtp", "password")
            .await
            .unwrap()
            .as_deref(),
        Some("dep-secret")
    );
    assert_eq!(
        store
            .secret(&a, "smtp", "password")
            .await
            .unwrap()
            .as_deref(),
        Some("a-secret")
    );
    assert_eq!(
        store
            .secret(&b, "smtp", "password")
            .await
            .unwrap()
            .as_deref(),
        Some("b-secret")
    );
    assert_eq!(
        store
            .secret_by_connection(&deployment(), &dep.id, "password")
            .await
            .unwrap()
            .as_deref(),
        Some("dep-secret")
    );
    // reading deployment connection by id through tenant scope must not fall back
    assert!(store
        .secret_by_connection(&a, &dep.id, "password")
        .await
        .unwrap()
        .is_none());
    assert_eq!(
        store
            .secret_by_connection(&b, &row_b.id, "password")
            .await
            .unwrap()
            .as_deref(),
        Some("b-secret")
    );

    // state transitions never cross scopes
    store.set_enabled(&a, "smtp", false).await.unwrap();
    assert!(!store.get(&a, "smtp").await.unwrap().unwrap().enabled);
    assert!(
        store
            .get(&deployment(), "smtp")
            .await
            .unwrap()
            .unwrap()
            .enabled
    );
    assert!(store.get(&b, "smtp").await.unwrap().unwrap().enabled);

    store
        .record_apply(&b, "smtp", false, Some("boom".into()))
        .await
        .unwrap();
    assert_eq!(
        store.get(&b, "smtp").await.unwrap().unwrap().status,
        "apply_error"
    );
    assert_eq!(
        store
            .get(&deployment(), "smtp")
            .await
            .unwrap()
            .unwrap()
            .status,
        "configured"
    );

    // updates in one scope never leak into another
    store
        .upsert(
            &b,
            "smtp",
            "email",
            true,
            json!({ "host": "tenant-b-updated.example" }),
            BTreeMap::new(),
        )
        .await
        .unwrap();
    assert_eq!(
        store.get(&a, "smtp").await.unwrap().unwrap().config_json["host"],
        json!("tenant-a.example")
    );
    assert_eq!(
        store
            .get(&deployment(), "smtp")
            .await
            .unwrap()
            .unwrap()
            .config_json["host"],
        json!("deployment.example")
    );
}

#[test]
fn tenant_scope_requires_non_empty_tenant_id() {
    assert!(ConnectionScope::tenant("").is_err());
    assert!(ConnectionScope::tenant("   ").is_err());
    assert_eq!(
        ConnectionScope::for_scope_columns(None, None).unwrap(),
        ConnectionScope::Deployment
    );
    assert_eq!(
        ConnectionScope::for_scope_columns(Some(""), None).unwrap(),
        ConnectionScope::Deployment
    );
    assert_eq!(
        ConnectionScope::for_scope_columns(Some(" acme "), None).unwrap(),
        ConnectionScope::tenant("acme").unwrap()
    );
    // A product instance is never relaxed into a tenant or deployment read.
    assert!(ConnectionScope::for_scope_columns(None, Some("tp-1")).is_err());
    assert!(ConnectionScope::for_scope_columns(Some("  "), Some("tp-1")).is_err());
}

#[test]
fn tenant_product_scope_validation_and_accessors() {
    assert!(ConnectionScope::tenant_product("", "tp-1").is_err());
    assert!(ConnectionScope::tenant_product("acme", "  ").is_err());
    let scope = ConnectionScope::tenant_product(" acme ", " tp-1 ").unwrap();
    assert_eq!(scope.as_str(), "tenant_product");
    assert_eq!(scope.tenant_id(), Some("acme"));
    assert_eq!(scope.tenant_product_id(), Some("tp-1"));
    assert_eq!(
        ConnectionScope::for_scope_columns(Some("acme"), Some("tp-1")).unwrap(),
        scope
    );
    assert_eq!(
        ConnectionScope::for_scope_columns(Some("acme"), None).unwrap(),
        ConnectionScope::tenant("acme").unwrap()
    );
    assert_eq!(
        ConnectionScope::for_scope_columns(None, None).unwrap(),
        ConnectionScope::Deployment
    );
    assert!(ConnectionScope::for_scope_columns(None, Some("tp-1")).is_err());
}

#[tokio::test]
async fn deployment_tenant_and_tenant_product_scopes_are_isolated() {
    let store = store();
    let dep = ConnectionScope::Deployment;
    let tenant_a = tenant("tenant-a");
    let product_a1 = ConnectionScope::tenant_product("tenant-a", "tp-1").unwrap();
    let product_a2 = ConnectionScope::tenant_product("tenant-a", "tp-2").unwrap();
    let product_b1 = ConnectionScope::tenant_product("tenant-b", "tp-1").unwrap();

    let scopes = [
        (
            "deployment",
            dep.clone(),
            "deployment.example",
            "dep-secret",
        ),
        (
            "tenant-a",
            tenant_a.clone(),
            "tenant-a.example",
            "ta-secret",
        ),
        (
            "tp-1",
            product_a1.clone(),
            "product-a1.example",
            "pa1-secret",
        ),
        (
            "tp-2",
            product_a2.clone(),
            "product-a2.example",
            "pa2-secret",
        ),
        (
            "tp-b1",
            product_b1.clone(),
            "product-b1.example",
            "pb1-secret",
        ),
    ];
    let mut connection_ids = BTreeMap::new();
    for (label, scope, host, secret) in &scopes {
        let row = store
            .upsert(
                scope,
                "smtp",
                "email",
                true,
                json!({ "host": host }),
                BTreeMap::from([("password".into(), Some((*secret).into()))]),
            )
            .await
            .unwrap();
        assert_eq!(row.data_scope, scope.as_str());
        assert_eq!(row.tenant_id.as_deref(), scope.tenant_id());
        assert_eq!(row.tenant_product_id.as_deref(), scope.tenant_product_id());
        assert_eq!(row.secret_fields, vec!["password".to_string()]);
        connection_ids.insert(*label, row.id);
    }

    for (_, scope, host, secret) in &scopes {
        let rows = store.list(scope).await.unwrap();
        assert_eq!(
            rows.len(),
            1,
            "scope {scope:?} must see exactly its own row"
        );
        assert_eq!(rows[0].config_json["host"], json!(host));
        let got = store.get(scope, "smtp").await.unwrap().unwrap();
        assert_eq!(got.config_json["host"], json!(host));
        assert_eq!(
            store
                .secret(scope, "smtp", "password")
                .await
                .unwrap()
                .as_deref(),
            Some(*secret)
        );
    }

    // No implicit cross-scope fallback: a product instance never reads tenant,
    // sibling product, or deployment rows (and vice versa).
    store
        .upsert(
            &dep,
            "s3",
            "storage",
            true,
            json!({ "bucket": "platform" }),
            BTreeMap::new(),
        )
        .await
        .unwrap();
    for scope in [&tenant_a, &product_a1, &product_a2, &product_b1] {
        assert!(store.get(scope, "s3").await.unwrap().is_none());
    }
    store
        .upsert(
            &tenant_a,
            "aliyun_sms",
            "sms",
            true,
            json!({ "region": "cn-hangzhou" }),
            BTreeMap::new(),
        )
        .await
        .unwrap();
    for scope in [&product_a1, &product_a2, &product_b1, &dep] {
        assert!(store.get(scope, "aliyun_sms").await.unwrap().is_none());
    }

    // Secrets and connection ids are scope-bound.
    let product_a1_id = connection_ids.get("tp-1").unwrap();
    assert!(store
        .secret_by_connection(&product_a2, product_a1_id, "password")
        .await
        .unwrap()
        .is_none());
    assert!(store
        .secret_by_connection(&tenant_a, product_a1_id, "password")
        .await
        .unwrap()
        .is_none());
    assert_eq!(
        store
            .secret_by_connection(&product_a1, product_a1_id, "password")
            .await
            .unwrap()
            .as_deref(),
        Some("pa1-secret")
    );

    // State transitions stay inside their own scope.
    store.set_enabled(&product_a1, "smtp", false).await.unwrap();
    assert!(
        !store
            .get(&product_a1, "smtp")
            .await
            .unwrap()
            .unwrap()
            .enabled
    );
    assert!(
        store
            .get(&product_a2, "smtp")
            .await
            .unwrap()
            .unwrap()
            .enabled
    );
    assert!(store.get(&tenant_a, "smtp").await.unwrap().unwrap().enabled);
    assert!(store.get(&dep, "smtp").await.unwrap().unwrap().enabled);

    store
        .record_apply(&product_a2, "smtp", false, Some("boom".into()))
        .await
        .unwrap();
    assert_eq!(
        store
            .get(&product_a2, "smtp")
            .await
            .unwrap()
            .unwrap()
            .status,
        "apply_error"
    );
    assert_eq!(
        store
            .get(&product_a1, "smtp")
            .await
            .unwrap()
            .unwrap()
            .status,
        "configured"
    );
}

#[test]
fn capability_menus_declare_surface_paths_and_owners() {
    let seeds = contributed_menu_seeds();
    let ids: BTreeSet<_> = seeds.iter().map(|seed| seed.id.as_str()).collect();
    assert_eq!(ids.len(), seeds.len(), "duplicate menu seed ids");
    for seed in &seeds {
        assert!(
            seed.surface.is_some(),
            "menu seed {} must declare an explicit surface",
            seed.id
        );
        assert_eq!(seed.owner_id, MODULE_ID);
    }

    // control deployment menus stay control
    let control = seeds
        .iter()
        .find(|seed| seed.id == "system.infra.mail")
        .expect("control mail menu");
    assert_eq!(control.surface, Some(MenuSurface::Control));
    assert_eq!(control.path.as_deref(), Some("/system/infra/mail"));

    // capability menus reuse the existing frontend component keys on distinct
    // tenant business paths
    let root = seeds
        .iter()
        .find(|seed| seed.id == "ops.infra")
        .expect("capability directory");
    assert_eq!(root.menu_type, "dir");
    assert_eq!(root.surface, Some(MenuSurface::Capability));
    assert!(root.permission.is_none());
    assert!(root.parent_id.is_none());

    let expected = [
        (
            "ops.infra.mail",
            "/ops/infra/mail",
            "system.infra.mail",
            "integrations.mail.access",
        ),
        (
            "ops.infra.sms",
            "/ops/infra/sms",
            "system.infra.sms",
            "integrations.sms.access",
        ),
        (
            "ops.infra.storage",
            "/ops/infra/storage",
            "system.infra.storage",
            "integrations.storage.access",
        ),
        (
            "ops.infra.channels",
            "/ops/infra/channels",
            "system.infra.channels",
            "integrations.channel.access",
        ),
    ];
    for (id, path, component_key, permission) in expected {
        let seed = seeds
            .iter()
            .find(|seed| seed.id == id)
            .unwrap_or_else(|| panic!("missing capability menu {id}"));
        assert_eq!(seed.parent_id.as_deref(), Some("ops.infra"));
        assert_eq!(seed.menu_type, "menu");
        assert_eq!(seed.surface, Some(MenuSurface::Capability));
        assert_eq!(seed.path.as_deref(), Some(path));
        assert_eq!(seed.component_key.as_deref(), Some(component_key));
        assert_eq!(seed.permission.as_deref(), Some(permission));
        assert_eq!(seed.owner_id, MODULE_ID);
        assert!(seed.icon.is_some());
    }

    let paths: BTreeSet<_> = seeds
        .iter()
        .filter_map(|seed| seed.path.as_deref())
        .collect();
    assert_eq!(
        paths.len(),
        seeds.iter().filter(|seed| seed.path.is_some()).count()
    );
}
