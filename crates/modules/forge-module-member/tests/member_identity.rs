use forge_module_member::{MemberIdentity, MemberStore, MemoryMemberStore};

#[tokio::test]
async fn creates_and_finds_email_identity() {
    let store = MemoryMemberStore::new();
    let identity = MemberIdentity::email(" Member@Example.COM ").unwrap();
    let member = store
        .create_with_identity(Some(identity.clone()), "Email user")
        .await
        .unwrap();
    assert_eq!(member.email.as_deref(), Some("member@example.com"));
    assert_eq!(
        store
            .find_by_identity(&identity)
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
        .create_with_identity(Some(MemberIdentity::email("member@example.com").unwrap()), "A")
        .await
        .unwrap();
    let error = store
        .create_with_identity(Some(MemberIdentity::email("MEMBER@example.com").unwrap()), "B")
        .await
        .unwrap_err();
    assert!(error.contains("identity already bound"));
}

#[tokio::test]
async fn binds_owned_identity_and_rejects_conflict() {
    let store = MemoryMemberStore::new();
    let owner = store.create_with_identity(None, "A").await.unwrap();
    let other = store.create_with_identity(None, "B").await.unwrap();
    let identity = MemberIdentity::mobile("+86 139-0000-0000").unwrap();
    let bound = store
        .bind_identity(&owner.id, &identity)
        .await
        .unwrap();
    assert_eq!(bound.mobile.as_deref(), Some("+8613900000000"));

    let error = store
        .bind_identity(&other.id, &identity)
        .await
        .unwrap_err();
    assert!(error.contains("identity already bound"));
}

#[tokio::test]
async fn test_only_flag_can_be_set_and_cleared() {
    let store = MemoryMemberStore::new();
    let member = store.create_with_identity(None, "tester").await.unwrap();
    assert!(!member.test_only);
    let enabled = store.set_test_only(&member.id, true).await.unwrap();
    assert!(enabled.test_only);
    let disabled = store.set_test_only(&member.id, false).await.unwrap();
    assert!(!disabled.test_only);
}
