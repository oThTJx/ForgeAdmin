//! Ignored by default. Run with:
//! `FORGE_DATABASE_URL=postgres://... cargo test -p forge-auth --features postgres -- --ignored`

#![cfg(feature = "postgres")]

use forge_auth::{
    AuthService, PgSessionStore, PgUserDirectory, UserAccount, UserDirectory, UserStatus,
};
use forge_core::AttrMap;
use forge_data_postgres::PgDatabase;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

fn database_url() -> Option<String> {
    std::env::var("FORGE_DATABASE_URL")
        .ok()
        .filter(|s| !s.is_empty())
}

#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"]
async fn postgres_login_authenticate_and_disable() {
    let url = database_url().expect("FORGE_DATABASE_URL");
    let db = PgDatabase::connect(&url).await.expect("connect");
    let users = Arc::new(PgUserDirectory::new(db.clone()));
    let sessions = Arc::new(PgSessionStore::new(db));
    users.ensure_schema().await.unwrap();
    sessions.ensure_schema().await.unwrap();

    // Isolate suite ids.
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let id = format!("pg-auth-{stamp}");
    let username = format!("u-{id}");

    let auth = AuthService::new(users.clone(), sessions.clone());
    let password = auth.hash_password("secret").unwrap();
    users
        .save(UserAccount {
            id: id.clone(),
            username: username.clone(),
            password,
            status: UserStatus::Active,
            permissions: vec!["x".into()],
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new().set("site", "pg"),
            allowed_entries: vec![],
        })
        .await
        .unwrap();

    let session = auth.login(&username, "secret").await.unwrap();
    let (_s, user, identity) = auth.authenticate(&session.session_id).await.unwrap();
    assert_eq!(user.id, id);
    assert_eq!(identity.attrs.get("site"), Some("pg"));

    auth.disable_user(&id).await.unwrap();
    let err = auth.authenticate(&session.session_id).await.unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("session missing") || msg.contains("disabled"),
        "unexpected: {msg}"
    );
}
