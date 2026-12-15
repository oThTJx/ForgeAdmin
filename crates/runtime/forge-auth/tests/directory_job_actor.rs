#![cfg(feature = "jobs")]

use forge_auth::{DirectoryJobActorValidator, MemoryUserDirectory, UserAccount, UserStatus};
use forge_jobs::{JobActor, JobActorValidator};
use forge_kernel::core::AttrMap;
use std::sync::Arc;

fn alice(perm_version: u64, status: UserStatus) -> UserAccount {
    UserAccount {
        id: "alice".into(),
        username: "alice".into(),
        password: "x".into(),
        status,
        permissions: vec!["jobs.run".into()],
        perm_version,
        deleted: false,
        attrs: AttrMap::new(),
        allowed_entries: vec![],
        locale: "zh-CN".into(),
        is_platform_admin: false,
    }
}

#[tokio::test]
async fn accepts_matching_live_user() {
    let users = Arc::new(MemoryUserDirectory::new());
    users.upsert(alice(3, UserStatus::Active)).await.unwrap();
    let v = DirectoryJobActorValidator::shared(users);
    let actor = JobActor {
        user_id: Some("alice".into()),
        perm_version: 3,
        ..JobActor::default()
    };
    assert!(v.validate(&actor).await.is_ok());
}

#[tokio::test]
async fn rejects_stale_perm_version_and_disabled() {
    let users = Arc::new(MemoryUserDirectory::new());
    users.upsert(alice(2, UserStatus::Active)).await.unwrap();
    let v = DirectoryJobActorValidator::shared(users.clone());
    let stale = JobActor {
        user_id: Some("alice".into()),
        perm_version: 1,
        ..JobActor::default()
    };
    assert!(v.validate(&stale).await.is_err());

    users.upsert(alice(2, UserStatus::Disabled)).await.unwrap();
    let current = JobActor {
        user_id: Some("alice".into()),
        perm_version: 2,
        ..JobActor::default()
    };
    assert!(v.validate(&current).await.is_err());
}

#[tokio::test]
async fn rejects_anonymous_and_missing_user() {
    let users = Arc::new(MemoryUserDirectory::new());
    let v = DirectoryJobActorValidator::shared(users);
    assert!(v.validate(&JobActor::default()).await.is_err());
    let missing = JobActor {
        user_id: Some("nope".into()),
        perm_version: 1,
        ..JobActor::default()
    };
    assert!(v.validate(&missing).await.is_err());
}
