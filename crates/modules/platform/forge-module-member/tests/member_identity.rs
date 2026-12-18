use forge_module_member::{MemberIdentity, MemoryMemberStore};

#[tokio::test]
async fn creates_and_finds_email_identity() {
    let store = MemoryMemberStore::new();
    let identity = MemberIdentity::email(" Member@Example.COM ").unwrap();
    let member = store
        .create_with_identity(Some(identity.clone()), "Email user", "default")
        .await
        .unwrap();
    assert_eq!(member.email.as_deref(), Some("member@example.com"));
    assert_eq!(
        store
            .find_by_identity(&identity, "default")
            .await
            .unwrap()
            .unwrap()
            .id,
        member.id
    );
}

#[tokio::test]
async fn duplicate_normalized_identity_is_rejected() {
    let store = MemoryMemberStore::new();
    store
        .create_with_identity(
            Some(MemberIdentity::email("member@example.com").unwrap()),
            "A",
            "default",
        )
        .await
        .unwrap();
    let error = store
        .create_with_identity(
            Some(MemberIdentity::email("MEMBER@example.com").unwrap()),
            "B",
            "default",
        )
        .await
        .unwrap_err();
    assert!(error.contains("identity already bound"));
}

#[tokio::test]
async fn same_identity_allowed_across_tenants() {
    let store = MemoryMemberStore::new();
    let identity = MemberIdentity::mobile("13800001111").unwrap();
    let a = store
        .create_with_identity(Some(identity.clone()), "A", "default")
        .await
        .unwrap();
    let b = store
        .create_with_identity(Some(identity.clone()), "B", "tenant-b")
        .await
        .unwrap();
    assert_ne!(a.id, b.id);
    assert_eq!(
        store
            .find_by_identity(&identity, "default")
            .await
            .unwrap()
            .unwrap()
            .id,
        a.id
    );
    assert_eq!(
        store
            .find_by_identity(&identity, "tenant-b")
            .await
            .unwrap()
            .unwrap()
            .id,
        b.id
    );
    assert!(store
        .find_by_identity(&identity, "other")
        .await
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn binds_owned_identity_and_rejects_conflict() {
    let store = MemoryMemberStore::new();
    let owner = store
        .create_with_identity(None, "A", "default")
        .await
        .unwrap();
    let other = store
        .create_with_identity(None, "B", "default")
        .await
        .unwrap();
    let identity = MemberIdentity::mobile("+86 139-0000-0000").unwrap();
    let bound = store.bind_identity(&owner.id, &identity).await.unwrap();
    assert_eq!(bound.mobile.as_deref(), Some("+8613900000000"));

    let error = store.bind_identity(&other.id, &identity).await.unwrap_err();
    assert!(error.contains("identity already bound"));
}

#[tokio::test]
async fn test_only_flag_can_be_set_and_cleared() {
    let store = MemoryMemberStore::new();
    let member = store
        .create_with_identity(None, "tester", "default")
        .await
        .unwrap();
    assert!(!member.test_only);
    let enabled = store.set_test_only(&member.id, true).await.unwrap();
    assert!(enabled.test_only);
    let disabled = store.set_test_only(&member.id, false).await.unwrap();
    assert!(!disabled.test_only);
}

#[test]
fn resolve_member_tenant_defaults_and_header() {
    use forge_module_member::{resolve_member_tenant, MemberTenantPolicy};
    use http::{HeaderMap, HeaderName, HeaderValue};

    let fixed = MemberTenantPolicy::fixed("acme");
    let empty = HeaderMap::new();
    assert_eq!(resolve_member_tenant(&fixed, &empty).unwrap(), "acme");

    let mut policy = MemberTenantPolicy {
        default_tenant: "acme".into(),
        header_name: Some("x-forge-tenant".into()),
        header_required: false,
        allowlist: Vec::new(),
    };
    assert_eq!(resolve_member_tenant(&policy, &empty).unwrap(), "acme");

    let mut headers = HeaderMap::new();
    headers.insert(
        HeaderName::from_static("x-forge-tenant"),
        HeaderValue::from_static("tenant-b"),
    );
    assert_eq!(
        resolve_member_tenant(&policy, &headers).unwrap(),
        "tenant-b"
    );

    policy.header_required = true;
    assert_eq!(
        resolve_member_tenant(&policy, &empty).unwrap_err(),
        "tenant_required"
    );

    policy.allowlist = vec!["acme".into()];
    assert_eq!(
        resolve_member_tenant(&policy, &headers).unwrap_err(),
        "tenant_not_allowed"
    );
    assert_eq!(
        resolve_member_tenant(&policy, &empty).unwrap_err(),
        "tenant_required"
    );
    policy.header_required = false;
    assert_eq!(resolve_member_tenant(&policy, &empty).unwrap(), "acme");
}

#[tokio::test]
async fn create_stamps_default_tenant_and_list_page_filters() {
    let store = MemoryMemberStore::new();
    let member = store
        .create_with_identity(None, "A", "default")
        .await
        .unwrap();
    assert_eq!(member.tenant_id, "default");

    let (all, total_all) = store.list_page(0, 50, None, None, None).await.unwrap();
    assert_eq!(total_all, 1);
    assert_eq!(all[0].id, member.id);

    let (scoped, total_scoped) = store
        .list_page(0, 50, None, None, Some("default"))
        .await
        .unwrap();
    assert_eq!(total_scoped, 1);
    assert_eq!(scoped[0].tenant_id, "default");

    let (other, total_other) = store
        .list_page(0, 50, None, None, Some("tenant-b"))
        .await
        .unwrap();
    assert_eq!(total_other, 0);
    assert!(other.is_empty());
}

#[tokio::test]
async fn list_by_ids_returns_only_requested_members_in_tenant() {
    let store = MemoryMemberStore::new();
    let a = store
        .create_with_identity(None, "A", "default")
        .await
        .unwrap();
    let b = store
        .create_with_identity(None, "B", "default")
        .await
        .unwrap();
    store
        .create_with_identity(None, "C", "default")
        .await
        .unwrap();

    let rows = store
        .list_by_ids(&[a.id.clone(), b.id.clone(), "missing".into()], None)
        .await
        .unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().any(|row| row.id == a.id));
    assert!(rows.iter().any(|row| row.id == b.id));

    let scoped = store
        .list_by_ids(std::slice::from_ref(&a.id), Some("tenant-b"))
        .await
        .unwrap();
    assert!(scoped.is_empty());
}

use forge_module_member::*;
