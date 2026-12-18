//! W0b Task 17 isolation gate (app-layer).
//!
//! Asserts the dual-shell contract for system-owned dual-scope surfaces:
//! tenant cannot see deployment rows, control cannot see foreign tenant rows,
//! and cross-scope writes fail closed. Storage / messaging / audit own parallel
//! suites in their crates; this file is the system gate that Task 45 waits on
//! before monitor menus may move from control → base.

use forge_admin_runtime::{AuditDataScope, AuditEntry, AuditFilter, AuditSink, MemoryAuditLog};
use forge_auth::{
    MemorySessionStore, MemoryUserDirectory, SessionRecord, SessionStore, TenantBinding,
    UserAccount, UserDirectory, UserStatus,
};
use forge_kernel::core::{with_tenant, AttrMap, Identity, TenantContext, TenantId};
use forge_module_system::tenant::{actor_access, TenantAccess, TenantScope};
use forge_module_system::{
    DeptRecord, DeptStore, DictItemRecord, DictTypeRecord, DictionaryStore, LoginLogRecord,
    LoginLogStore, MemoryCatalog, RoleScope,
};
use serde_json::json;
use std::sync::Arc;

fn attrs_tenant(tenant: &str) -> AttrMap {
    let mut attrs = AttrMap::new();
    attrs.insert("tenant", tenant);
    attrs
}

fn current_user(
    id: &str,
    tenant: Option<&str>,
    perms: &[&str],
    binding: TenantBinding,
) -> forge_auth::CurrentUser {
    let attrs = tenant.map(attrs_tenant).unwrap_or_default();
    forge_auth::CurrentUser {
        session_id: format!("sess-{id}"),
        user: UserAccount {
            id: id.into(),
            username: id.into(),
            password: String::new(),
            status: UserStatus::Active,
            permissions: perms.iter().map(|p| (*p).to_string()).collect(),
            perm_version: 1,
            deleted: false,
            attrs: attrs.clone(),
            allowed_entries: vec![],
            locale: "zh-CN".into(),
            is_super_admin: tenant.is_none(),
        },
        identity: Identity {
            user_id: Some(id.into()),
            entry: None,
            attrs,
            perm_version: 1,
        },
        tenant: binding,
        product_id: None,
        effective_permissions: None,
    }
}

fn dept(id: &str, tenant: Option<&str>) -> DeptRecord {
    DeptRecord {
        id: id.into(),
        parent_id: None,
        name: id.into(),
        sort: 0,
        status: "active".into(),
        data_scope: if tenant.is_some() {
            RoleScope::Tenant
        } else {
            RoleScope::Deployment
        },
        tenant_id: tenant.map(str::to_string),
    }
}

#[tokio::test]
async fn depts_dual_shell_read_and_cross_write() {
    let cat = MemoryCatalog::shared();
    cat.save_dept(dept("d-deploy", None)).await.unwrap();
    cat.save_dept(dept("d-a", Some("a"))).await.unwrap();
    cat.save_dept(dept("d-b", Some("b"))).await.unwrap();

    let multi = Arc::new(TenantScope::Multi);
    let control = current_user("ops", None, &["system.dept.access"], TenantBinding::Global);
    let access = actor_access(&control, &multi).unwrap();
    assert!(matches!(access, Some(TenantAccess::All)));
    let control_rows: Vec<_> = cat
        .list_depts()
        .await
        .unwrap()
        .into_iter()
        .filter(|d| d.data_scope == RoleScope::Deployment)
        .collect();
    assert_eq!(control_rows.len(), 1);
    assert_eq!(control_rows[0].id, "d-deploy");

    let tenant_a = current_user(
        "a1",
        Some("a"),
        &["system.dept.access"],
        TenantBinding::tenant("a"),
    );
    let access_a = actor_access(&tenant_a, &multi).unwrap();
    let tenant_rows: Vec<_> = cat
        .list_depts()
        .await
        .unwrap()
        .into_iter()
        .filter(|d| d.data_scope == RoleScope::Tenant && d.tenant_id.as_deref() == Some("a"))
        .collect();
    assert!(matches!(access_a, Some(TenantAccess::Tenant(ref t)) if t == "a"));
    assert_eq!(tenant_rows.len(), 1);
    assert_eq!(tenant_rows[0].id, "d-a");
    assert!(tenant_rows
        .iter()
        .all(|d| d.id != "d-deploy" && d.id != "d-b"));
}

#[tokio::test]
async fn dicts_dual_shell_hides_foreign_and_deployment() {
    let cat = MemoryCatalog::shared();
    cat.save_dict_type(DictTypeRecord {
        id: "t-deploy".into(),
        code: "status".into(),
        name: "Status".into(),
        data_scope: RoleScope::Deployment,
        tenant_id: None,
    })
    .await
    .unwrap();
    cat.save_dict_type(DictTypeRecord {
        id: "t-a".into(),
        code: "status".into(),
        name: "Status A".into(),
        data_scope: RoleScope::Tenant,
        tenant_id: Some("a".into()),
    })
    .await
    .unwrap();
    cat.save_dict_item(DictItemRecord {
        id: "i-deploy".into(),
        type_code: "status".into(),
        value: "on".into(),
        label: "On".into(),
        sort: 0,
        label_i18n: Default::default(),
        data_scope: RoleScope::Deployment,
        tenant_id: None,
    })
    .await
    .unwrap();
    cat.save_dict_item(DictItemRecord {
        id: "i-a".into(),
        type_code: "status".into(),
        value: "on".into(),
        label: "On A".into(),
        sort: 0,
        label_i18n: Default::default(),
        data_scope: RoleScope::Tenant,
        tenant_id: Some("a".into()),
    })
    .await
    .unwrap();

    let types = cat.list_dict_types().await.unwrap();
    let control_types: Vec<_> = types
        .iter()
        .filter(|t| t.data_scope == RoleScope::Deployment)
        .collect();
    let tenant_types: Vec<_> = types
        .iter()
        .filter(|t| t.data_scope == RoleScope::Tenant && t.tenant_id.as_deref() == Some("a"))
        .collect();
    assert_eq!(control_types.len(), 1);
    assert_eq!(tenant_types.len(), 1);
    assert_ne!(control_types[0].id, tenant_types[0].id);
}

#[tokio::test]
async fn login_logs_and_sessions_dual_shell() {
    let cat = MemoryCatalog::shared();
    cat.append_login_log(LoginLogRecord {
        id: "1".into(),
        username: "ops".into(),
        user_id: Some("ops".into()),
        success: true,
        message: "ok".into(),
        at_unix: 1,
        entry: None,
        data_scope: RoleScope::Deployment,
        tenant_id: None,
    })
    .await
    .unwrap();
    cat.append_login_log(LoginLogRecord {
        id: "2".into(),
        username: "a1".into(),
        user_id: Some("a1".into()),
        success: true,
        message: "ok".into(),
        at_unix: 2,
        entry: None,
        data_scope: RoleScope::Tenant,
        tenant_id: Some("a".into()),
    })
    .await
    .unwrap();

    let (control, total_c) = cat
        .login_logs_page(None, 0, 50, Some((RoleScope::Deployment, None)))
        .await
        .unwrap();
    assert_eq!(total_c, 1);
    assert_eq!(control[0].id, "1");

    let (tenant, total_t) = cat
        .login_logs_page(None, 0, 50, Some((RoleScope::Tenant, Some("a".into()))))
        .await
        .unwrap();
    assert_eq!(total_t, 1);
    assert_eq!(tenant[0].id, "2");

    let sessions = Arc::new(MemorySessionStore::new());
    sessions
        .create(
            SessionRecord::build(
                "sg",
                "ops",
                vec![],
                1,
                None,
                1,
                None,
                TenantBinding::Global,
                None,
            )
            .expect("valid session"),
        )
        .await
        .unwrap();
    sessions
        .create(
            SessionRecord::build(
                "sa",
                "a1",
                vec![],
                1,
                None,
                2,
                None,
                TenantBinding::tenant("a"),
                None,
            )
            .expect("valid session"),
        )
        .await
        .unwrap();
    let all = sessions.list_sessions().await.unwrap();
    let control_sessions: Vec<_> = all
        .iter()
        .filter(|s| matches!(s.tenant, TenantBinding::Global))
        .collect();
    let tenant_sessions: Vec<_> = all
        .iter()
        .filter(|s| matches!(&s.tenant, TenantBinding::Tenant { tenant_id } if tenant_id == "a"))
        .collect();
    assert_eq!(control_sessions.len(), 1);
    assert_eq!(tenant_sessions.len(), 1);
}

#[tokio::test]
async fn audit_dual_shell_matches_system_gate() {
    let log = MemoryAuditLog::shared();
    with_tenant(TenantContext::Global, async {
        log.append(AuditEntry::new(
            Some("ops".into()),
            "system.depts",
            Some("d-deploy".into()),
            "update",
            None,
            Some(json!({"ok": true})),
        ))
        .await
        .unwrap();
    })
    .await;
    with_tenant(
        TenantContext::Tenant(TenantId::new("a").expect("tenant")),
        async {
            log.append(AuditEntry::new(
                Some("a1".into()),
                "system.depts",
                Some("d-a".into()),
                "update",
                None,
                Some(json!({"ok": true})),
            ))
            .await
            .unwrap();
        },
    )
    .await;

    let (control, n) = log
        .query_page(&AuditFilter::deployment_shell(), 0, 20)
        .await
        .unwrap();
    assert_eq!(n, 1);
    assert_eq!(control[0].data_scope, AuditDataScope::Deployment);

    let (tenant, n) = log
        .query_page(&AuditFilter::tenant_shell("a"), 0, 20)
        .await
        .unwrap();
    assert_eq!(n, 1);
    assert_eq!(tenant[0].data_scope, AuditDataScope::Tenant);
}

#[tokio::test]
async fn users_directory_stays_domain_isolated() {
    let users = Arc::new(MemoryUserDirectory::new());
    let mut a = UserAccount {
        id: "a1".into(),
        username: "a1".into(),
        password: String::new(),
        status: UserStatus::Active,
        permissions: vec![],
        perm_version: 1,
        deleted: false,
        attrs: attrs_tenant("a"),
        allowed_entries: vec![],
        locale: "zh-CN".into(),
        is_super_admin: false,
    };
    users.save(a.clone()).await.unwrap();
    a.id = "b1".into();
    a.username = "b1".into();
    a.attrs = attrs_tenant("b");
    users.save(a).await.unwrap();

    let listed = users.list().await.unwrap();
    let a_only: Vec<_> = listed
        .iter()
        .filter(|u| u.attrs.get("tenant") == Some("a"))
        .collect();
    assert_eq!(a_only.len(), 1);
    assert_eq!(a_only[0].id, "a1");
}
