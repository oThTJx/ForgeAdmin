use std::collections::BTreeSet;

use forge_module_storage::{
    BoundaryDraft, FileFormat, MemoryUploadPolicyStore, PolicyStoreError, UploadPolicyDraft,
    UploadPolicyStore,
};

#[tokio::test]
async fn boundary_update_is_atomic_when_an_enabled_policy_conflicts() {
    let store = MemoryUploadPolicyStore::seeded();
    let before = store.get_boundary().await.unwrap();
    let mut draft: BoundaryDraft = before.clone().into();
    draft.allowed_formats = BTreeSet::from([FileFormat::Png]);

    let err = store
        .update_boundary(before.revision, draft, "admin".into())
        .await
        .unwrap_err();

    assert!(err.to_string().contains("avatar"), "{err}");
    assert_eq!(store.get_boundary().await.unwrap(), before);
}

#[tokio::test]
async fn stale_policy_revision_returns_conflict() {
    let store = MemoryUploadPolicyStore::seeded();
    let policy = store.get_policy("avatar".into()).await.unwrap().unwrap();

    let err = store
        .set_policy_enabled("avatar".into(), policy.revision + 1, false, "admin".into())
        .await
        .unwrap_err();

    assert!(matches!(err, PolicyStoreError::RevisionConflict { .. }));
}

#[tokio::test]
async fn default_policy_cannot_be_disabled() {
    let store = MemoryUploadPolicyStore::seeded();
    let policy = store.get_policy("default".into()).await.unwrap().unwrap();

    let err = store
        .set_policy_enabled("default".into(), policy.revision, false, "admin".into())
        .await
        .unwrap_err();

    assert!(err.to_string().contains("default"), "{err}");
    assert!(
        store
            .get_policy("default".into())
            .await
            .unwrap()
            .unwrap()
            .enabled
    );
}

#[tokio::test]
async fn creating_custom_policy_validates_the_global_boundary() {
    let store = MemoryUploadPolicyStore::seeded();
    let err = store
        .create_policy(
            forge_module_storage::CreateUploadPolicy {
                key: "oversized".into(),
                policy: UploadPolicyDraft {
                    name_zh: "超限".into(),
                    name_en: "Oversized".into(),
                    description_zh: String::new(),
                    description_en: String::new(),
                    enabled: true,
                    overrides: forge_module_storage::UploadPolicyOverrides {
                        max_file_bytes: Some(21 * 1024 * 1024),
                        ..Default::default()
                    },
                },
            },
            "admin".into(),
        )
        .await
        .unwrap_err();

    assert!(err.to_string().contains("max_file_bytes"), "{err}");
    assert!(store
        .get_policy("oversized".into())
        .await
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn successful_boundary_update_increments_revision_and_actor() {
    let store = MemoryUploadPolicyStore::seeded();
    let before = store.get_boundary().await.unwrap();
    let mut draft: BoundaryDraft = before.clone().into();
    draft.max_file_bytes = 10 * 1024 * 1024;

    let updated = store
        .update_boundary(before.revision, draft, "admin".into())
        .await
        .unwrap();

    assert_eq!(updated.revision, before.revision + 1);
    assert_eq!(updated.updated_by, "admin");
    assert_eq!(updated.max_file_bytes, 10 * 1024 * 1024);
}

#[tokio::test]
async fn policy_update_is_immutable_by_key_and_returns_a_new_revision() {
    let store = MemoryUploadPolicyStore::seeded();
    let before = store.get_policy("avatar".into()).await.unwrap().unwrap();
    let updated = store
        .update_policy(
            "avatar".into(),
            before.revision,
            UploadPolicyDraft {
                name_zh: "成员头像".into(),
                name_en: "Member avatar".into(),
                description_zh: before.description_zh.clone(),
                description_en: before.description_en.clone(),
                enabled: true,
                overrides: before.overrides.clone(),
            },
            "admin".into(),
        )
        .await
        .unwrap();

    assert_eq!(updated.key, "avatar");
    assert_eq!(updated.revision, before.revision + 1);
    assert_eq!(updated.updated_by, "admin");
    assert_eq!(updated.name_en, "Member avatar");
}
